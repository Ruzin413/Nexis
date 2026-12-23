"""How much of a Word document is lost on its way through a PDF file and back.

  python compare.py original.docx made.docx [original.pdf made.pdf]     one file, with what differs
  python compare.py --table <folder of originals> <folder with PDFs> name=<folder of results> ...

Letters of both documents are matched first; what each letter and each paragraph looks like is
then compared, with all styles worked out. A loss is the share that is wrong, in percent.
"""
import re, sys, zipfile, difflib, collections, json, os
from concurrent.futures import ProcessPoolExecutor
from lxml import etree
W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
R = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"
MC = "{http://schemas.openxmlformats.org/markup-compatibility/2006}"
WP = "{http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing}"
A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
VML = "{urn:schemas-microsoft-com:vml}"

def val(e, name="val"): return None if e is None else e.get(W + name)
def on(e): return None if e is None else val(e) not in ("0", "false", "off", "none")
def num(v, d=0):
    try: return int(float(v))
    except (TypeError, ValueError): return d
def is_complex(c): return "\u0900" <= c <= "\u097f"

class Doc:
    def __init__(self, path):
        self.zip = zipfile.ZipFile(path)
        x = lambda n: etree.fromstring(self.zip.read(n)) if n in self.zip.namelist() else None
        self.root, st, self.numbering = x("word/document.xml"), x("word/styles.xml"), x("word/numbering.xml")
        self.styles, self.default, self.rdef, self.pdef = {}, {}, {}, {}
        self.theme = {}
        t = next((n for n in self.zip.namelist() if n.startswith("word/theme/theme")), None)
        if t:
            t = x(t)
            for k, n in (("major", "majorFont"), ("minor", "minorFont")):
                f = t.find(f".//{A}{n}/{A}latin"); self.theme[k] = f.get("typeface") if f is not None else ""
            for c in t.iterfind(f".//{A}clrScheme/*"):
                e = c[0]; self.theme[etree.QName(c).localname] = e.get("lastClr") or e.get("val")
        if st is not None:
            for s in st.iter(W + "style"):
                self.styles[s.get(W + "styleId")] = s
                if s.get(W + "default") in ("1", "true"): self.default[s.get(W + "type")] = s.get(W + "styleId")
            d = st.find(W + "docDefaults")
            if d is not None:
                self.rdef = self.rpr(d.find(f"{W}rPrDefault/{W}rPr")); self.pdef = self.ppr(d.find(f"{W}pPrDefault/{W}pPr"))
        self.cache = {}
        self.rels = {}
        r = x("word/_rels/document.xml.rels")
        for e in r if r is not None else []: self.rels[e.get("Id")] = (e.get("Type").rsplit("/", 1)[1], e.get("Target"))
        self.nums = {}
        if self.numbering is not None:
            abst = {a.get(W + "abstractNumId"): a for a in self.numbering.iter(W + "abstractNum")}
            for n in self.numbering.iter(W + "num"):
                a = abst.get(val(n.find(W + "abstractNumId")))
                lv = {l.get(W + "ilvl"): l for l in a.iter(W + "lvl")} if a is not None else {}
                self.nums[n.get(W + "numId")] = (val(n.find(W + "abstractNumId")), lv)
        self.counts = {}
        self.pars, self.shapes, self.sects = [], [], []
        self.read()

    def color(self, e):
        if e is None: return None
        t = e.get(W + "themeColor"); v = e.get(W + "val")
        if v and v != "auto": return v.upper()
        return self.theme.get({"text1": "dk1"}.get(t, t), "000000").upper() if t else "000000"
    def rpr(self, e):
        o = {}
        if e is None: return o
        f = e.find(W + "rFonts")
        if f is not None:
            for k, a in (("font", "ascii"), ("fcs", "cs")):
                t = f.get(W + ("asciiTheme" if a == "ascii" else "cstheme")); v = f.get(W + a)
                if t: v = self.theme.get("major" if t.startswith("major") else "minor")
                if v: o[k] = v
        for k, t in (("b", "b"), ("bcs", "bCs"), ("i", "i"), ("ics", "iCs"), ("strike", "strike"), ("caps", "caps")):
            v = on(e.find(W + t))
            if v is not None: o[k] = v
        for k, t in (("sz", "sz"), ("szcs", "szCs")):
            v = val(e.find(W + t))
            if v: o[k] = num(v)
        if e.find(W + "color") is not None: o["color"] = self.color(e.find(W + "color"))
        if e.find(W + "u") is not None: o["u"] = val(e.find(W + "u")) not in ("none", None)
        if e.find(W + "highlight") is not None: o["hl"] = val(e.find(W + "highlight"))
        s = e.find(W + "shd")
        if s is not None and s.get(W + "fill") not in (None, "auto", "FFFFFF"): o["hl"] = {"FFFF00": "yellow"}.get(s.get(W + "fill"), s.get(W + "fill"))
        if e.find(W + "vertAlign") is not None: o["va"] = val(e.find(W + "vertAlign"))
        p = e.find(W + "position")
        if p is not None and num(val(p)): o["va"] = "superscript" if num(val(p)) > 0 else "subscript"
        return o
    def ppr(self, e):
        o = {}
        if e is None: return o
        if e.find(W + "jc") is not None: o["jc"] = {"start": "left", "end": "right"}.get(val(e.find(W + "jc")), val(e.find(W + "jc")))
        s = e.find(W + "spacing")
        if s is not None:
            for k in ("before", "after", "line"):
                if s.get(W + k) is not None: o[k] = num(s.get(W + k))
            if s.get(W + "line"): o["rule"] = s.get(W + "lineRule", "auto")
        n = e.find(W + "ind")
        if n is not None:
            for k, names in (("left", ("left", "start")), ("right", ("right", "end"))):
                for a in names:
                    if n.get(W + a) is not None: o[k] = num(n.get(W + a))
            if n.get(W + "firstLine") is not None: o["first"] = num(n.get(W + "firstLine"))
            if n.get(W + "hanging") is not None: o["first"] = -num(n.get(W + "hanging"))
        if e.find(W + "outlineLvl") is not None: o["ol"] = num(val(e.find(W + "outlineLvl")))
        if e.find(W + "contextualSpacing") is not None: o["ctx"] = on(e.find(W + "contextualSpacing"))
        n = e.find(W + "numPr")
        if n is not None:
            if n.find(W + "numId") is not None: o["num"] = val(n.find(W + "numId"))
            if n.find(W + "ilvl") is not None: o["lvl"] = val(n.find(W + "ilvl"))
        t = e.find(W + "tabs")
        if t is not None: o["tabs"] = tuple(sorted((num(x.get(W + "pos")), val(x)) for x in t if val(x) != "clear"))
        return o
    def style(self, sid, depth=0):
        if sid in self.cache: return self.cache[sid]
        s = self.styles.get(sid)
        if s is None or depth > 20: return {}, {}
        p, r = self.style(val(s.find(W + "basedOn")), depth + 1) if s.find(W + "basedOn") is not None else ({}, {})
        p, r = {**p, **self.ppr(s.find(W + "pPr"))}, {**r, **self.rpr(s.find(W + "rPr"))}
        self.cache[sid] = p, r
        return p, r
    def role(self, sid):
        for _ in range(20):
            s = self.styles.get(sid)
            if s is None: return ""
            n = (val(s.find(W + "name")) or "").lower()
            if re.fullmatch(r"heading \d", n): return "h" + n[-1]
            if n == "title": return "title"
            sid = val(s.find(W + "basedOn"))
        return ""

    def read(self):
        sect = []
        def blocks(e, where, tstyle):
            for c in e:
                t = c.tag
                if t == W + "p":
                    self.par(c, where, tstyle); s = c.find(f"{W}pPr/{W}sectPr")
                    if s is not None and where[0] == "body": sect.append(s); self.sects.append(self.sect(s))
                elif t == W + "tbl": self.table(c, where)
                elif t == W + "sdt": blocks(c.find(W + "sdtContent"), where, tstyle)
                elif t in (W + "ins", W + "smartTag", W + "customXml"): blocks(c, where, tstyle)
                elif t == W + "sectPr": self.sects.append(self.sect(c))
        self.blocks = blocks; self.tables = []
        blocks(self.root.find(W + "body"), ("body",), {})
        self.main = len(self.pars)
        notes = [("footnotes", "note"), ("endnotes", "note")]
        parts = [(k, v) for f, v in notes for k in [f"word/{f}.xml"]] + [("word/" + t.lstrip("/").removeprefix("word/"), k) for k, t in self.rels.values() if k in ("header", "footer")]
        for name, kind in parts:
            if name not in self.zip.namelist(): continue
            root = etree.fromstring(self.zip.read(name))
            if kind == "note":
                for n in root:
                    if n.get(W + "type") in (None, "normal"): blocks(n, ("note",), {})
            else: blocks(root, (kind,), {})
        self.notes = len(self.root.findall(f".//{W}footnoteReference")) + len(self.root.findall(f".//{W}endnoteReference"))

    def sect(self, s):
        g = lambda t, *a: [num(s.find(W + t).get(W + x)) if s.find(W + t) is not None else 0 for x in a]
        c = s.find(W + "cols"); n = num(c.get(W + "num"), 1) if c is not None else 1
        return dict(size=g("pgSz", "w", "h"), mar=g("pgMar", "left", "right", "top", "bottom"), cols=n, title=s.find(W + "titlePg") is not None, at=len(self.pars))

    def table(self, t, where):
        index = len(self.tables); pr = t.find(W + "tblPr"); sid = val(pr.find(W + "tblStyle")) if pr is not None else None
        style = self.styles.get(sid) if sid else self.styles.get(self.default.get("table"))
        sp, sr = self.style(sid) if sid else ({}, {})
        look = pr.find(W + "tblLook") if pr is not None else None
        cond, borders, chain, x = {}, {}, [], style
        while x is not None and len(chain) < 10: chain.append(x); x = self.styles.get(val(x.find(W + "basedOn")))
        def edges(e):
            o = {}
            for b in e if e is not None else []:
                o[{"start": "left", "end": "right"}.get(etree.QName(b).localname, etree.QName(b).localname)] = val(b) not in ("nil", "none", None)
            return o
        for x in reversed(chain):
            borders.update(edges(x.find(f"{W}tblPr/{W}tblBorders")))
            for c in x.findall(W + "tblStylePr"): cond[c.get(W + "type")] = c
        if pr is not None: borders.update(edges(pr.find(W + "tblBorders")))
        flag = lambda n, bit: look is not None and (look.get(W + n) in ("1", "true") if look.get(W + n) is not None else bool(int(look.get(W + "val", "0"), 16) & bit))
        rows = t.findall(W + "tr"); info = dict(rows=len(rows), cells={}, grid=[num(g.get(W + "w")) for g in t.findall(f"{W}tblGrid/{W}gridCol")], heading=[])
        self.tables.append(info)
        if where[0] != "body" or len(where) > 1 and where[1] is not None: pass
        above = {}
        for ri, r in enumerate(rows):
            col = num(val(r.find(f"{W}trPr/{W}gridBefore"))); info["heading"].append(r.find(f"{W}trPr/{W}tblHeader") is not None)
            cells = [c for c in r.iter(W + "tc") if next(a for a in c.iterancestors(W + "tr")) is r]
            for ci, c in enumerate(cells):
                p = c.find(W + "tcPr"); g = lambda n: p.find(W + n) if p is not None else None
                span = num(val(g("gridSpan")), 1); vm = g("vMerge")
                cont = vm is not None and val(vm) in (None, "continue")
                conds = [n for n, ok in (("band1Horz", not flag("noHBand", 0x200) and (ri - (1 if flag("firstRow", 0x20) else 0)) % 2 == 0), ("firstCol", ci == 0 and flag("firstColumn", 0x80)), ("firstRow", ri == 0 and flag("firstRow", 0x20))) if ok and n in cond]
                fill, sty = None, dict(sr); spp = dict(sp); b = dict(borders)
                for n in conds:
                    s = cond[n].find(f"{W}tcPr/{W}shd")
                    if s is not None: fill = s.get(W + "fill")
                    sty.update(self.rpr(cond[n].find(W + "rPr"))); spp.update(self.ppr(cond[n].find(W + "pPr")))
                s = g("shd")
                if s is not None: fill = s.get(W + "fill")
                if fill in ("auto", "FFFFFF"): fill = None
                own = edges(g("tcBorders")); last = ri + 1 == len(rows)
                e = [own.get("top", b.get("top" if ri == 0 else "insideH", False)), own.get("bottom", b.get("bottom" if last else "insideH", False)), own.get("left", b.get("left" if col == 0 else "insideV", False)), own.get("right", b.get("right" if ci + 1 == len(cells) else "insideV", False))]
                if cont and col in above: at = above[col]; info["cells"][at]["h"] += 1; info["cells"][at]["edges"][1] = e[1]
                else: at = (ri, ci); info["cells"][at] = dict(span=span, h=1, fill=(fill or "").upper(), edges=e, col=col)
                above[col] = at
                self.blocks(c, (where[0], (index, *at)), (spp, sty)); col += span
        # Lines of a cell may be given by the one beside it.
        for (ri, ci), c in info["cells"].items():
            n = info["cells"].get((ri, ci + 1)); u = info["cells"].get((ri + c["h"], ci))
            if n and (n["edges"][2] or c["edges"][3]): n["edges"][2] = c["edges"][3] = True
            if u and u["col"] == c["col"] and (u["edges"][0] or c["edges"][1]): u["edges"][0] = c["edges"][1] = True

    def label(self, f):
        n = f.get("num")
        if not n or n == "0" or n not in self.nums: return None
        a, lv = self.nums[n]; l = num(f.get("lvl")); L = lv.get(str(l))
        if L is None: return None
        c = self.counts.setdefault(a, {}); start = lambda i: num(val(lv[str(i)].find(W + "start")), 1) if str(i) in lv else 1
        c[l] = c.get(l, start(l) - 1) + 1
        for k in [k for k in c if k > l]: del c[k]
        fmt, text = val(L.find(W + "numFmt")), val(L.find(W + "lvlText")) or ""
        if fmt == "bullet": return ("•", l)
        if fmt == "none": return None
        def show(i):
            v, f2 = c.get(i, start(i)), val(lv[str(i)].find(W + "numFmt")) if str(i) in lv else "decimal"
            if f2 and "etter" in f2: s = chr(96 + (v - 1) % 26 + 1)
            elif f2 and "oman" in f2:
                s = ""
                for q, r in ((100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")):
                    while v >= q: s += r; v -= q
            elif f2 == 'hindiNumbers': s = ''.join(chr(0x966 + int(x)) for x in str(v))
            else: s = str(v)
            return s.upper() if f2 and f2.startswith("upper") else s
        return (re.sub(r"%(\d)", lambda m: show(int(m[1]) - 1), text), l)

    def par(self, p, where, tstyle):
        pr = p.find(W + "pPr"); own = self.ppr(pr)
        sid = val(pr.find(W + "pStyle")) if pr is not None else None
        sid = sid or self.default.get("paragraph"); sp, sr = self.style(sid)
        tp, tr = tstyle or ({}, {})
        merged = {**sp, **own}
        nf = {}
        if merged.get("num") in self.nums:
            L = self.nums[merged["num"]][1].get(str(num(merged.get("lvl"))))
            if L is not None: nf = self.ppr(L.find(W + "pPr"))
        f = {**self.pdef, **tp, **({**nf, **sp} if "num" in sp and "num" not in own else {**sp, **nf}), **own}
        me = dict(where=where, f=f, role=self.role(sid), style=sid, letters=[], text="", fields=set(), breaks=0, pics=[], sect=len(self.sects), label=None)
        self.pars.append(me)
        base = {**self.rdef, **tr, **sr}; field = []; link = [None]
        def runs(e):
            for c in e:
                t = c.tag
                if t == W + "r": run(c)
                elif t == W + "hyperlink":
                    r = c.get(R + "id"); link[0] = self.rels.get(r, (0, "?"))[1] if r else "#"; runs(c); link[0] = None
                elif t == W + "fldSimple": me["fields"].add((c.get(W + "instr") or "").split()[0]); runs(c)
                elif t == W + "sdt": runs(c.find(W + "sdtContent"))
                elif t in (W + "ins", W + "smartTag"): runs(c)
        def run(r):
            rp = r.find(W + "rPr"); f = dict(base)
            if rp is not None and rp.find(W + "rStyle") is not None: f.update(self.style(val(rp.find(W + "rStyle")))[1])
            f.update(self.rpr(rp)); kids = list(r)
            for c in kids:
                t = c.tag
                if t == MC + "AlternateContent":
                    ch = c.find(MC + "Choice"); kids_ = list(ch) if ch is not None else []
                    for k in kids_: self.shape(k, me, where)
                elif t in (W + "drawing", W + "pict", W + "object"): self.shape(c, me, where)
                elif t == W + "t": put(c.text or "", f)
                elif t in (W + "tab", W + "ptab"): put("\t", f)
                elif t == W + "br":
                    if val(c, "type") == "page": me["breaks"] += 1
                    elif val(c, "type") is None: put("\n", f)
                elif t == W + "noBreakHyphen": put("-", f)
                elif t == W + "sym": put(chr(int(val(c, "char"), 16)), f)
                elif t in (W + "footnoteReference", W + "endnoteReference"):
                    if c.get(W + "customMarkFollows") is None: put("¹", {**f, "va": "superscript"})
                elif t == W + "fldChar":
                    k = val(c, "fldCharType")
                    if k == "begin": field.append("")
                    elif k == "separate" and field: 
                        w = field[-1].split()
                        if w: me["fields"].add(w[0])
                        m = re.search(r'HYPERLINK\s+(?:\\l\s+)?"([^"]+)"', field[-1])
                        if m: link[0] = "#" if "\\l" in field[-1] else m[1]
                    elif field:
                        w = field.pop().split()
                        if w: me["fields"].add(w[0])
                        if w and w[0] == "HYPERLINK": link[0] = None
                elif t == W + "instrText" and field: field[-1] += c.text or ""
        def put(s, f):
            me["text"] += s
            for ch in s:
                if ch.isspace(): continue
                x = is_complex(ch)
                me["letters"].append((ch, dict(font=f.get("fcs" if x else "font", "Times New Roman"), size=f.get("szcs" if x else "sz", 20), bold=f.get("bcs" if x else "b", False), italic=f.get("ics" if x else "i", False), color=f.get("color", "000000"), marks=(bool(f.get("u")), bool(f.get("strike")), f.get("hl") if f.get("hl") != "none" else None, f.get("va") if f.get("va") != "baseline" else None), link=link[0])))
        runs(p)
        if me["text"].strip() or me["pics"]: me["label"] = self.label(f)

    def shape(self, e, me, where):
        for d in e.iter(WP + "inline", WP + "anchor", ):
            x = d.find(WP + "extent"); size = (int(x.get("cx")) / 12700, int(x.get("cy")) / 12700)
            box = d.find(f".//{W}txbxContent"); pic = d.find(f".//{A}blip") is not None
            kind = ("pic" if pic else "box" if box is not None else "shape", d.tag == WP + "anchor")
            off = [int(o.text) / 12700 for o in d.findall(f"*/{WP}posOffset")]
            self.shapes.append((kind, size, where[0])); me["pics"].append((kind, size))
            if box is not None: self.blocks(box, ("box" if where[0] == "body" else where[0],), {})
        for v in e.iter(VML + "shape", VML + "rect"):
            if v.getparent().tag == W + "pict" and v.find(VML + "imagedata") is not None:
                m = dict(x.split(":", 1) for x in (v.get("style") or "").split(";") if ":" in x); g = lambda k: float(re.sub(r"[^\d.]", "", m.get(k, "0")) or 0)
                self.shapes.append((("pic", False), (g("width"), g("height")), where[0])); me["pics"].append(0)

def match(a, b):
    """Pairs of places of equal letters, words first."""
    def words(s):
        out, at = [], 0
        for w, x in s: out.append((w, at)); at += len(w)
        return out
    A_, B_ = words(a), words(b); pairs = []
    ta, tb = "".join(w for w, _ in A_), "".join(w for w, _ in B_)
    def small(i1, i2, j1, j2):
        if i1 < i2 and j1 < j2 and (i2 - i1) * (j2 - j1) < 4_000_000:
            for m in difflib.SequenceMatcher(None, ta[i1:i2], tb[j1:j2], False).get_matching_blocks(): pairs.extend((i1 + m.a + k, j1 + m.b + k) for k in range(m.size) if m.size > 1 or i2 - i1 < 4)
    sm = difflib.SequenceMatcher(None, [w for w, _ in A_], [w for w, _ in B_], False)
    at = lambda s, i, t: s[i][1] if i < len(s) else len(t)
    for op, i1, i2, j1, j2 in sm.get_opcodes():
        p, q, r, s = at(A_, i1, ta), at(A_, i2, ta), at(B_, j1, tb), at(B_, j2, tb)
        if op == "equal": pairs.extend((p + k, r + k) for k in range(q - p))
        else: small(p, q, r, s)
    return pairs

class Score:
    def __init__(self): self.d = collections.OrderedDict(); self.notes = []
    def add(self, k, right, all_, note=None):
        r = self.d.setdefault(k, [0, 0]); r[0] += right; r[1] += all_
        if note and right < all_: self.notes.append(f"{k}: {note}")

NAMES = ["text", "paragraphs", "headings", "lists", "tables", "cell looks", "bold, italic", "size", "colour", "font", "marks", "links", "alignment", "indents", "spacing", "columns", "pictures", "headers", "footnotes", "text boxes", "page", "page breaks", "look of pages"]

def compare(orig, made, pdfs=None):
    a, b, s = Doc(orig), Doc(made), Score()
    norm = lambda c: {"\u2011": "-", "\u00ad": "", "\uf0b7": "•"}.get(c, c)
    def flat(d, wheres):
        L, W_ = [], []
        for i, p in enumerate(d.pars):
            if p["where"][0] not in wheres: continue
            for w in (p["text"] or "").split():
                W_.append((w, 0))
            L += [(c, f, i) for c, f in p["letters"]]
        return L, W_
    # The text proper, text boxes included.
    la, wa = flat(a, ("body", "box")); lb, wb = flat(b, ("body", "box"))
    pairs = match(wa, wb); s.add("text", 2 * len(pairs), len(la) + len(lb))
    if len(pairs) * 2 < (len(la) + len(lb)):
        pa, pb = {i for i, _ in pairs}, {j for _, j in pairs}
        for L, P, n in ((la, pa, "missing"), (lb, pb, "too much")):
            t = "".join(c if i not in P else "\0" for i, (c, _, _) in enumerate(L)); t = [x for x in t.split("\0") if x]
            if t: s.notes.append(f"text {n}: " + " | ".join(t)[:300])
    # Letters.
    skip_mark = lambda c: c in "¹"
    seen = set()
    for i, j in pairs:
        (c, x, pi), (_, y, pj) = la[i], lb[j]
        if skip_mark(c): continue
        def one(k, ok, m):
            key = (k, pi); s.add(k, ok, 1, None if key in seen else f"{a.pars[pi]['text'][:30]!r} at {c!r}: {m}")
            if not ok: seen.add(key)
        one("bold, italic", (bool(x["bold"]), bool(x["italic"])) == (bool(y["bold"]), bool(y["italic"])), f"{x['bold']},{x['italic']} -> {y['bold']},{y['italic']}")
        one("size", abs(x["size"] - y["size"]) <= 1, f"{x['size']} -> {y['size']}")
        one("colour", x["color"] == y["color"], f"{x['color']} -> {y['color']}")
        one("font", x["font"].lower() == y["font"].lower(), f"{x['font']} -> {y['font']}")
        if any(x["marks"]) or any(y["marks"]): one("marks", x["marks"] == y["marks"], f"{x['marks']} -> {y['marks']}")
        # Word's PDF files link the lines of contents that had no links before: nothing is lost by it.
        if y["link"] == "#" and not x["link"]: y = {**y, "link": None}
        if x["link"] or y["link"]: one("links", (x["link"] or "").rstrip("/") == (y["link"] or "").rstrip("/"), f"{x['link']} -> {y['link']}")
    # Paragraphs: where they end.
    to = dict(pairs); ends = lambda L: {i for i in range(len(L)) if i + 1 == len(L) or L[i][2] != L[i + 1][2]}
    ea, eb = ends(la), ends(lb); both = sum(1 for i in ea if to.get(i) in eb)
    s.add("paragraphs", 2 * both, len(ea) + len(eb), f"{len(ea)} -> {len(eb)}, {both} alike")
    of = collections.defaultdict(collections.Counter)
    body = collections.Counter(f["size"] for _, f, _ in la).most_common(1)[0][0] if la else 20
    for i, j in pairs: of[la[i][2]][lb[j][2]] += 1
    gaps = lambda d, i: None if i == 0 or d.pars[i - 1]["where"] != d.pars[i]["where"] or not d.pars[i - 1]["letters"] else (0 if d.pars[i]["f"].get("ctx") and d.pars[i - 1]["style"] == d.pars[i]["style"] else max(d.pars[i - 1]["f"].get("after", 0), d.pars[i]["f"].get("before", 0)))
    for i, c in of.items():
        x = a.pars[i]; j = c.most_common(1)[0][0]; y = b.pars[j]; n = f"{x['text'][:30]!r}"
        # Large or bold text of its own that had no style yet gains one.
        big = not x["role"] and x["letters"] and all(f["size"] >= 1.2 * body or f["bold"] for _, f in x["letters"])
        if (x["role"] or y["role"]) and not big: s.add("headings", x["role"] == y["role"], 1, f"{n}: {x['role']} -> {y['role']}")
        lx, ly = x["label"], y["label"]
        typed = not lx and ly and x["text"].startswith(ly[0] + " ")
        if typed: ly = None
        if lx or ly: s.add("lists", lx == ly, 1, f"{n}: {lx} -> {ly}")
        ind = [[abs(p["f"].get(k, 0)) if k != "first" else p["f"].get(k, 0) for k in ("left", "first", "right")] for p in (x, y)]
        cell = len(x["where"]) > 1
        s.add("alignment", x["f"].get("jc", "left") == y["f"].get("jc", "left"), 1, f"{n}: {x['f'].get('jc')} -> {y['f'].get('jc')}")
        if not typed: s.add("indents", all(abs(p - q) <= 40 for p, q in zip(*ind)), 1, f"{n}: {ind[0]} -> {ind[1]}")
        g, h = gaps(a, i), gaps(b, j)
        if g is not None and h is not None: s.add("spacing", abs(g - h) <= 30, 1, f"{n}: above {g} -> {h}")
        if len(x["letters"]) > 90:
            ln = lambda p: p["f"].get("line", 240) / 240 if p["f"].get("rule", "auto") == "auto" else -p["f"]["line"] / 20
            p, q = ln(x), ln(y); s.add("spacing", abs(p - q) <= 0.03, 1, f"{n}: lines {p:.2f} -> {q:.2f}")
        s.add("columns", a.sects[min(x["sect"], len(a.sects) - 1)]["cols"] == b.sects[min(y["sect"], len(b.sects) - 1)]["cols"], len(x["letters"]) and 1, f"{n}")
        s.add("text boxes", (x["where"][0] == "box") == (y["where"][0] == "box"), 1, f"{n}: {x['where'][0]} -> {y['where'][0]}")
    # Tables: the place of each cell with text, and its looks.
    cells = collections.defaultdict(collections.Counter); inside = collections.Counter()
    for i, j in pairs:
        wa_, wb_ = a.pars[la[i][2]]["where"], b.pars[lb[j][2]]["where"]
        ca, cb = wa_[1] if len(wa_) > 1 else None, wb_[1] if len(wb_) > 1 else None
        if ca: cells[ca][cb] += 1
        elif cb: inside[cb[0]] += 1
    tab = {}
    for ca, c in cells.items(): tab.setdefault(ca[0], collections.Counter()).update({cb[0]: n for cb, n in c.items() if cb})
    for ca, c in cells.items():
        cb = c.most_common(1)[0][0]; x = a.tables[ca[0]]["cells"][ca[1:]]; y = b.tables[cb[0]]["cells"][cb[1:]] if cb else None
        main = tab[ca[0]].most_common(1); same = bool(cb and main and cb[0] == main[0][0])
        ok = same and ca[1:] == cb[1:] and (x["span"] == 1) == (y["span"] == 1) and x["h"] == y["h"]
        s.add("tables", ok, 1, f"table {ca[0]} {ca[1:]} {x['span']}x{x['h']} -> {cb} {y and (y['span'], y['h'])}")
        s.add("cell looks", bool(y) and x["fill"] == y["fill"], 1, f"{ca}: fill {x['fill']} -> {y and y['fill']}")
        s.add("cell looks", bool(y) and x["edges"] == y["edges"], 1, f"{ca}: lines {x['edges']} -> {y and y['edges']}")
    if inside: s.add("tables", 0, len(inside), f"{len(inside)} tables that were none")
    # Pictures.
    pic = lambda d: [(k, z) for k, z, w in d.shapes if w == "body" and k[0] == "pic"]
    pa, pb = pic(a), pic(b); left = list(pb)
    for k, z in pa:
        hit = next((q for q in left if abs(q[1][0] - z[0]) < 0.08 * z[0] + 2 and abs(q[1][1] - z[1]) < 0.08 * z[1] + 2), None)
        if hit: left.remove(hit)
        s.add("pictures", (1 + (hit[0][1] == k[1])) if hit else 0, 2, f"{k} {z} -> {hit}")
    if left: s.add("pictures", 0, len(left) * 2, f"{len(left)} too many: {left[:4]}")
    # Headers and footers with their fields; footnotes.
    for kind in (("header", "footer"), ("note",)):
        k = "footnotes" if kind[0] == "note" else "headers"
        (x, wx), (y, wy) = flat(a, kind), flat(b, kind)
        if kind[0] == "note": s.add(k, min(a.notes, b.notes) * 20, max(a.notes, b.notes) * 20, f"{a.notes} -> {b.notes}")
        else:
            fx, fy = [{f for p in d.pars if p["where"][0] in kind for f in p["fields"]} & {"PAGE", "NUMPAGES"} for d in (a, b)]
            s.add(k, 10 * len(fx & fy), 10 * len(fx | fy), f"fields {fx} -> {fy}")
        u = lambda w: list(dict.fromkeys(w)) if k == "headers" else w
        tx = [w for w in u(wx) if not w[0].isdigit()]; ty = [w for w in u(wy) if not w[0].isdigit()]
        if tx or ty: s.add(k, 2 * len(match(tx, ty)), sum(len(w) for w, _ in tx + ty), f"{' '.join(w for w, _ in tx)[:80]!r} -> {' '.join(w for w, _ in ty)[:80]!r}")
    x, y = a.sects[-1], b.sects[-1]
    for k in ("size", "mar"):
        for p, q in zip(x[k], y[k]): s.add("page", abs(p - q) <= 40, 1, f"{k} {x[k]} -> {y[k]}")
    if pdfs: pages(*pdfs, s)
    return s

def pages(p, q, s):
    import numpy as np, pypdfium2 as pdf
    from PIL import Image, ImageFilter
    x, y = pdf.PdfDocument(p), pdf.PdfDocument(q)
    words = lambda d: [set((w, n) for w, n in _count(pg.get_textpage().get_text_bounded().split())) for pg in d]
    wx, wy = words(x), words(y); n = max(len(x), len(y))
    for i in range(n):
        u, v = wx[i] if i < len(x) else set(), wy[i] if i < len(y) else set()
        s.add("page breaks", 2 * len(u & v), len(u) + len(v), f"page {i + 1}: {len(u)} and {len(v)} words, {len(u & v)} alike")
        def ink(d):
            if i >= len(d): return None
            im = d[i].render(scale=0.7).to_pil().convert("L").filter(ImageFilter.GaussianBlur(2.2)); return 255 - np.asarray(im, float)
        A1, B1 = ink(x), ink(y)
        if A1 is None or B1 is None: s.add("look of pages", 0, 100, f"page {i + 1} only on one side"); continue
        h, w = max(A1.shape[0], B1.shape[0]), max(A1.shape[1], B1.shape[1]); P, Q = np.zeros((h, w)), np.zeros((h, w)); P[:A1.shape[0], :A1.shape[1]] = A1; Q[:B1.shape[0], :B1.shape[1]] = B1
        same = 100 * (1 - np.abs(P - Q).sum() / max(1, (P + Q).sum())); s.add("look of pages", same, 100, f"page {i + 1}: {100 - same:.0f} %" if same < 85 else None)

def _count(ws):
    c = collections.Counter()
    for w in ws: c[w] += 1; yield w, c[w]

def job(t):
    kind, name, args = t
    try: return kind, name, dict(compare(*args).d), None
    except Exception as e: return kind, name, None, f"{type(e).__name__}: {e}"

if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if sys.argv[1] != "--table":
        s = compare(sys.argv[1], sys.argv[2], sys.argv[3:5] if len(sys.argv) > 4 else None)
        for k in NAMES:
            if k in s.d and s.d[k][1]: print(f"{k:14} {100 * (1 - s.d[k][0] / s.d[k][1]):6.1f} %")
        print("\n".join(s.notes[:int(os.environ.get("NOTES", 60))])); sys.exit()
    orig = sys.argv[2]; sets = [x.split("=") for x in sys.argv[3:]]; jobs = []
    only = os.environ.get("ONLY", "").split()
    for kind, spec in sets:
        folder, pdf = spec.split(",")
        for f in sorted(os.listdir(folder)):
            n = f[:-5]
            if f.endswith(".docx") and (not only or n in only) and os.path.exists(f"{orig}/{f}"):
                q = f"{folder}/{n}.pdf"; jobs.append((kind, n, (f"{orig}/{f}", f"{folder}/{f}", (f"{pdf}/{n}.pdf", q) if os.path.exists(q) else None)))
    res = collections.defaultdict(dict)
    with ProcessPoolExecutor(4) as pool:
        for kind, n, d, err in pool.map(job, jobs):
            if err: print("FAILED", kind, n, err)
            else: res[kind][n] = d
    kinds = [k for k, _ in sets]; common = set.intersection(*(set(res[k]) for k in kinds)) if len(kinds) > 1 else set(res[kinds[0]])
    # Each document counts the same: the mean of its losses.
    loss = lambda d, k: 100 * (1 - d[k][0] / d[k][1]) if k in d and d[k][1] else None
    print(f"{len(common)} documents\n{'loss in %':14}" + "".join(f"{k:>14}" for k in kinds)); total = collections.Counter()
    for k in NAMES:
        row = []
        for kind in kinds:
            v = [x for n in common if (x := loss(res[kind][n], k)) is not None]; row.append(sum(v) / len(v) if v else None)
            total[kind] += row[-1] or 0
        print(f"{k:14}" + "".join(f"{x:14.1f}" if x is not None else f"{'-':>14}" for x in row))
    print(f"{'sum':14}" + "".join(f"{total[k]:14.1f}" for k in kinds))
    print("\nby document (mean of the lines)")
    for n in sorted(common): print(f"{n:14}" + "".join(f"{(lambda v: sum(v) / len(v))([x for q in NAMES if (x := loss(res[k][n], q)) is not None]):14.1f}" for k in kinds))
    json.dump({k: {n: res[k][n] for n in res[k]} for k in kinds}, open("last.json", "w"))
