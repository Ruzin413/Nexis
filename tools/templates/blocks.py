"""What a slide can show besides text: cards, steps, numbers, a time line, a
plan, a list, a circle, a table, a chart. Each fills the place it gets and sets
its text smaller until everything fits."""

import math

from kit import Para, has_icon


def texts(deck, items, key, w, size, least, h, bold=False, font=None, gap=0):
    """The size at which this text of all items stays below `h`."""
    from recipe import tall

    face = deck.head if font == "head" else deck.body
    def most(s):
        return max([tall(i.get(key, ""), w, s, face, bold, 1, gap) for i in items] + [0])
    while size > least and most(size) > h:
        size -= 1
    return size, most(size)


def longest(items, key):
    from recipe import wide

    return max([w for i in items for w in str(i.get(key, "")).split()] + [""], key=lambda w: wide(w, "Segoe UI"))


def whole(deck, items, key, w, size, least, h):
    """Like `texts` for headings and numbers, whose words are not broken."""
    from recipe import wide

    size, _ = texts(deck, items, key, w, size, least, h, True, "head")
    while size > 9 and wide(longest(items, key), deck.head, True) * size * 4 / 3 > w - 4:
        size -= 1
    return texts(deck, items, key, w, size, 9, h, True, "head")


def same_ink(deck, d, n, x, y, w, h, size, bold=False):
    """The accents as letters, or the color of text when one of them could
    not be read: all alike."""
    all_ = [accent(deck, i) for i in range(n)]
    good = [deck.ink(d, a, x, y, w, h, size, bold) == a for a in dict.fromkeys(all_)]
    return all_ if all(good) else ["tx1"] * n


def figure(deck, n):
    t = str(n)
    return "".join(chr(0x0966 + int(c)) for c in t) if deck.lang == "ne-NP" else t


def accent(deck, i):
    return f"accent{i % 6 + 1}" if deck.look["many"] else deck.look["accent"]


def on(deck, color, size=16, bold=False):
    """Letters for a fill of this color."""
    from kit import contrast, rgb_of

    def worst(c):
        return min(contrast(rgb_of(c, s), rgb_of(color, s)) for _, s in deck.sets)
    return max(("bg1", "tx1"), key=worst)


def panel(deck, d, x, y, w, h, i=0, fill=None):
    """The box of this design; gives the color of letters on it."""
    look = deck.look
    kind = fill or look["fill"]
    a = accent(deck, i)
    shadow = (16, 4, 20) if look["shadow"] else None
    paint = dict(soft="bg2", solid=a, outline=None, white="bg1", tint=a + "@14").get(kind)
    line = (a if kind == "outline" else "tx1@22", look["line"] or (1.5 if kind == "outline" else 0)) if look["line"] or kind == "outline" else None
    if kind == "none":
        return "tx1"
    d.round(x, y, w, h, look["corner"], paint, line, shadow=shadow, name="Box") if look["corner"] else d.rect(x, y, w, h, paint, line, shadow=shadow, name="Box")
    return on(deck, a) if kind == "solid" else "tx1"


def badge(deck, d, cx, cy, size, item, i, letters="tx1", solid=False):
    """The icon or number of a box."""
    kind = deck.look["icon"]
    a = accent(deck, i)
    r = size / 2
    name, word = item.get("icon"), item.get("sign") or figure(deck, i + 1)
    ink = on(deck, a)
    if solid:
        a, ink = letters, a
    if kind == "plain":
        if has_icon(name):
            d.icon(name, cx, cy, size * 0.86, a if solid else a, 2)
        else:
            d.text(cx - r, cy - r, size * 1.6, size, word, size * 0.62, a, font="head", anchor="ctr", name="Number")
        return
    if kind == "square":
        d.round(cx - r, cy - r, size, size, min(deck.look["corner"], r), a, name="Badge")
    elif kind == "ring":
        d.dot(cx, cy, r - 1, None, (a, 2.5), name="Badge")
        ink = a
    else:
        d.dot(cx, cy, r, a, name="Badge")
    if has_icon(name):
        d.icon(name, cx, cy, size * 0.52, ink, 2)
    else:
        d.text(cx - r, cy - r, size, size, word, size * 0.34, ink, al="ctr", anchor="ctr", font="head", name="Number", wrap=False)


def cards(deck, d, s, x, y, w, h):
    """"items" with "icon", "head" and "text", in columns."""
    items = s["items"][:8]
    n = len(items)
    cols = s.get("columns") or (n if n <= 4 else math.ceil(n / 2))
    rows = math.ceil(n / cols)
    gap = s.get("gap", 24)
    cw, ch = (w - gap * (cols - 1)) / cols, (h - gap * (rows - 1)) / rows
    boxed = deck.look["fill"] != "none"
    pad = 26 if boxed else 4
    has_badge = any(i.get("icon") or i.get("sign") for i in items) or s.get("numbers")
    side = rows > 1 and cw > 300 or s.get("icons") == "left"
    mark = (56 if side or rows > 1 else 72 if cols < 4 else 60) if has_badge else 0
    iw = cw - 2 * pad - (mark + 16 if side and mark else 0)
    top = 0 if side else mark + (18 if mark else 0)
    big = 26 if cols < 4 and rows == 1 else 20
    hs, hh = whole(deck, items, "head", iw, big, 13, (ch - 2 * pad - top) * 0.4)
    ts, th = texts(deck, items, "text", iw, 21 if cols < 4 and rows == 1 else 18, 12, ch - 2 * pad - top - hh - 8, gap=4)
    need = max(2 * pad + top + hh + 8 + th, mark + 2 * pad)
    ch = min(ch, max(need + 14, h * 0.76 if rows == 1 and boxed else 0))
    y += (h - ch * rows - gap * (rows - 1)) * (0.25 if boxed else 0.35)
    for i, item in enumerate(items):
        px, py = x + (i % cols) * (cw + gap), y + (i // cols) * (ch + gap)
        ink = panel(deck, d, px, py, cw, ch, i)
        solid = deck.look["fill"] == "solid"
        if deck.look.get("strip"):
            d.rect(px, py, cw, 6, accent(deck, i), name="Strip")
        if mark:
            badge(deck, d, px + pad + mark / 2, py + pad + mark / 2, mark, item, i, ink, solid)
        tx, ty = px + pad + (mark + 16 if side and mark else 0), py + pad + top
        d.text(tx, ty, iw, hh, item["head"], hs, ink, font="head", b=deck.look["bold"] or None, name="Heading")
        if item.get("text"):
            d.text(tx, ty + hh + 8, iw, max(th, ch - 2 * pad - top - hh - 8), [Para(t, sz=ts, color=ink, after=4) for t in item["text"].split("\n")], ts, ink)


def steps(deck, d, s, x, y, w, h):
    """"items" one after the other: on a line, as arrows or as stairs."""
    items = s["items"][:7]
    n = len(items)
    kind = s.get("style") or deck.look["steps"]
    if kind == "stairs":
        gap = 14
        cw = (w - gap * (n - 1)) / n
        low = h * 0.52
        hs, hh = whole(deck, items, "head", cw - 32, 22, 12, 70)
        ts, th = texts(deck, items, "text", cw - 32, 18, 12, low - hh - 70)
        for i, item in enumerate(items):
            a = accent(deck, i)
            ch = low + (h - low) * i / max(n - 1, 1)
            px, py = x + i * (cw + gap), y + h - ch
            d.rect(px, py, cw, ch, a, name="Step")
            c = on(deck, a)
            d.text(px + 16, py + 12, cw - 32, 40, item.get("sign") or figure(deck, i + 1), 24, c, font="head", name="Number")
            d.text(px + 16, py + 56, cw - 32, hh, item["head"], hs, c, font="head", b=deck.look["bold"] or None, name="Heading")
            d.text(px + 16, py + 60 + hh, cw - 32, max(20, low - hh - 66), item.get("text", ""), ts, c)
        return
    if kind == "arrows":
        cw = w / n
        high = 96
        hs, hh = whole(deck, items, "head", cw - 78, 22, 11, high - 14)
        ts, th = texts(deck, items, "text", cw - 32, 20, 12, h - high - 40, gap=4)
        top = y + max(0, (h - high - 24 - th) * 0.36)
        for i, item in enumerate(items):
            a = accent(deck, i)
            d.shape("homePlate" if i == 0 else "chevron", x + i * cw, top, cw + (12 if i < n - 1 else 0), high, a, adj=(30000,), text=item["head"], sz=hs, color=on(deck, a), font="head",
                    pad=(18 if i == 0 else 36, 4, 26, 4), al="l", name="Step")
            d.text(x + i * cw + 16, top + high + 24, cw - 32, max(th, 60), [Para(t, sz=ts, after=4) for t in item.get("text", "").split("\n")], ts)
        return
    cw, r = w / n, 46
    hs, hh = whole(deck, items, "head", cw - 24, 24, 12, 80)
    ts, th = texts(deck, items, "text", cw - 24, 21 if n < 5 else 18, 12, h - 2 * r - 40 - hh, gap=4)
    top = y + max(0, (h - 2 * r - 32 - hh - th) * 0.42)
    d.line(x + cw / 2, top + r, x + w - cw / 2, top + r, "tx1@40", 2.5, "dash" if deck.look.get("dashed") else None)
    for i, item in enumerate(items):
        cx = x + cw * (i + 0.5)
        d.dot(cx, top + r, r + 6, "bg1", name="Gap")
        badge(deck, d, cx, top + r, 2 * r, item, i)
        d.text(cx - cw / 2 + 12, top + 2 * r + 20, cw - 24, hh, item["head"], hs, "tx1", al="ctr", font="head", b=deck.look["bold"] or None, name="Heading")
        d.text(cx - cw / 2 + 12, top + 2 * r + 26 + hh, cw - 24, max(th, 40), item.get("text", ""), ts, "tx1", al="ctr")


def numbers(deck, d, s, x, y, w, h):
    """"items" with a "value" in large letters and what it means as "text"."""
    items = s["items"][:6]
    n = len(items)
    if s.get("style") == "down":
        rh = h / n
        size, _ = whole(deck, items, "value", w * 0.34, 48, 18, rh * 0.8)
        ts, _ = texts(deck, items, "text", w * 0.6, 20, 12, rh - 14)
        for i, item in enumerate(items):
            py = y + i * rh
            if i:
                d.line(x, py, x + w, py, "tx1@25", 1)
            c = deck.ink(d, accent(deck, i), x, py, w * 0.34, rh, size)
            d.text(x, py, w * 0.36, rh, item["value"], size, c, font="head", anchor="ctr", name="Value")
            d.text(x + w * 0.38, py, w * 0.6, rh, item["text"], ts, "tx1", anchor="ctr")
        return
    gap = 24
    cw = (w - gap * (n - 1)) / n
    boxed = deck.look["fill"] != "none"
    pad = 22 if boxed else 6
    size, vh = whole(deck, items, "value", cw - 2 * pad, 60 if n < 4 else 48 if n == 4 else 40, 18, h * 0.55)
    ts, th = texts(deck, items, "text", cw - 2 * pad, 22 if n < 4 else 18, 12, h - vh - 2 * pad)
    ch = min(h, max(vh + th + 2 * pad + 12, h * 0.5 if boxed else 0))
    y += (h - ch) * 0.36
    inks = same_ink(deck, d, n, x, y, w, ch, size)
    for i, item in enumerate(items):
        px = x + i * (cw + gap)
        ink = panel(deck, d, px, y, cw, ch, i)
        if not boxed and i:
            d.line(px - gap / 2, y + 8, px - gap / 2, y + ch - 8, "tx1@25", 1)
        c = ink if deck.look["fill"] == "solid" else inks[i]
        d.text(px + pad, y + pad, cw - 2 * pad, vh, item["value"], size, c, font="head", anchor="ctr", name="Value")
        d.text(px + pad, y + pad + vh + 4, cw - 2 * pad, th + 6, item["text"], ts, ink)


def timeline(deck, d, s, x, y, w, h):
    """"items" with "date", "head" and "text", above and below a line."""
    items = s["items"][:8]
    n = len(items)
    cw = w / n
    both = n > 4
    tw = cw * (1.7 if both else 1) - 24
    room = h / 2 - 34 if both else h * 0.72 - 40
    ds, dh = texts(deck, items, "date", tw, 18 if both else 22, 11, 44, True)
    hs, hh = whole(deck, items, "head", tw, 22 if both else 26, 12, 84)
    ts, th = texts(deck, items, "text", tw, 18 if both else 21, 12, room - dh - hh - 10)
    mid = y + h / 2 if both else y + h * 0.28
    d.rect(x, mid - 3, w, 6, deck.look["accent"], name="Time line")
    inks = same_ink(deck, d, n, x, y, w, h, ds, True)
    for i, item in enumerate(items):
        a = accent(deck, i)
        cx = x + cw * (i + 0.5) if both else x + cw * i + 14
        up = both and i % 2 == 0
        d.dot(cx, mid, 13, "bg1", (a, 6), name="Date")
        left = min(max(cx - tw / 2, x), x + w - tw) if both else cx - 14
        al = "ctr" if both and x < cx - tw / 2 and cx + tw / 2 < x + w else "l" if left == x or not both else "r"
        top = mid - 26 - dh - hh - th - 6 if up else mid + 26
        if both:
            d.line(cx, mid - 13 if up else mid + 13, cx, mid - 24 if up else mid + 24, a, 2)
        d.text(left, top, tw, dh, item["date"], ds, inks[i], al=al, b=True, name="Date")
        d.text(left, top + dh, tw, hh, item["head"], hs, "tx1", al=al, font="head", b=deck.look["bold"] or None, name="Heading")
        d.text(left, top + dh + hh + 4, tw, max(th, 24), item.get("text", ""), ts, "tx1", al=al)


def plan(deck, d, s, x, y, w, h):
    """Work over time: "periods" are the columns; each of "rows" has a "name"
    and "bars": text, first and last period (from 0)."""
    periods, rows = s["periods"][:12], s["rows"][:8]
    side = min(200, w * 0.2)
    cw = (w - side) / len(periods)
    head = 44
    rh = min(96, (h - head) / len(rows))
    names, _ = texts(deck, rows, "name", side - 16, 16, 10, rh - 8, True)
    bars = [dict(text=b["text"], w=(b["to"] - b["from"] + 1) * cw) for r in rows for b in r["bars"]]
    size = 17
    from recipe import tall, wide
    while size > 9 and any(tall(b["text"], b["w"] - 34, size, deck.body) > rh - 22 or max(wide(v, deck.body) for v in b["text"].split() + [""]) * size * 4 / 3 > b["w"] - 30 for b in bars):
        size -= 1
    for i, p in enumerate(periods):
        px = x + side + i * cw
        if i % 2 == 0:
            d.rect(px, y, cw, head + rh * len(rows), "bg2", name="Column")
        d.text(px, y, cw, head, p, 15 if cw > 70 else 13, "tx1", al="ctr", anchor="ctr", b=True, name="Period")
    for r, row in enumerate(rows):
        py = y + head + r * rh
        a = accent(deck, r)
        d.line(x, py, x + w, py, "tx1@25", 1)
        d.text(x, py, side - 16, rh, row["name"], names, "tx1", anchor="ctr", b=True, name="Work")
        for bar in row["bars"]:
            text = bar["text"]
            first, last = max(0, min(bar["from"] - 1, len(periods) - 1)), max(0, min(bar["to"] - 1, len(periods) - 1))
            d.round(x + side + first * cw + 6, py + 9, (last - first + 1) * cw - 12, rh - 18, deck.look["corner"] or 0.01, a, text=text, sz=size, color=on(deck, a), al="l", pad=(12, 2, 8, 2), name="Task")


def list_(deck, d, s, x, y, w, h):
    """"items" below each other: "sign" (a time, a number) or "icon", "head", "text"."""
    items = s["items"][:9]
    n = len(items)
    cols = 2 if n > 5 and w > 700 or s.get("columns") == 2 else 1
    rows = math.ceil(n / cols)
    cw = (w - 48 * (cols - 1)) / cols
    rh = min(s.get("height", 132), h / rows)
    signed = any(i.get("sign") for i in items)
    from recipe import tall
    size = 22
    while size > 11 and signed and max(tall(i.get("sign", ""), 118, size, deck.head, True) for i in items) > size * 2.1:
        size -= 1
    side = 130 if signed else 76
    tw = cw - side
    hs, hh = whole(deck, items, "head", tw, 23, 12, rh * 0.5)
    ts, th = texts(deck, items, "text", tw, 19, 12, rh - hh - 12)
    inks = same_ink(deck, d, n, x, y, w, h, size, True)
    for i, item in enumerate(items):
        px, py = x + (i // rows) * (cw + 48), y + (i % rows) * rh
        if i % rows and s.get("rules", True):
            d.line(px, py, px + cw, py, "tx1@25", 1)
        if signed:
            d.text(px, py, 122, rh, item.get("sign", ""), size, inks[i], anchor="ctr", font="head", name="Sign")
        else:
            badge(deck, d, px + 28, py + rh / 2, min(60, rh - 14), item, i)
        used = hh + (th + 2 if th else 0)
        top = py + (rh - used) / 2
        d.text(px + side, top, tw, hh, item["head"], hs, "tx1", font="head", b=deck.look["bold"] or None, anchor="b" if th else "ctr", name="Heading")
        if item.get("text"):
            d.text(px + side, top + hh + 2, tw, th, item["text"], ts, "tx1")


def cycle(deck, d, s, x, y, w, h):
    """"items" around a middle ("middle"), with arrows from one to the next."""
    items = s["items"][:6]
    n = len(items)
    bw, bh = min(330, w * 0.31), min(138, h * 0.31)
    cx, cy = x + w / 2, y + h / 2
    rx, ry = (w - bw) / 2, (h - bh) / 2
    hs, hh = whole(deck, items, "head", bw - 32, 21, 12, bh * 0.42)
    ts, th = texts(deck, items, "text", bw - 28, 18, 12, bh - hh - 18)
    at = [(cx + rx * math.cos(math.radians(360 * i / n - 90)), cy + ry * math.sin(math.radians(360 * i / n - 90))) for i in range(n)]
    for i in range(n):
        a = 360 * (i + 0.5) / n - 90
        px, py = cx + rx * 0.98 * math.cos(math.radians(a)), cy + ry * 0.98 * math.sin(math.radians(a))
        p, q = at[i], at[(i + 1) % n]
        turn = math.degrees(math.atan2(q[1] - p[1], q[0] - p[0]))
        d.shape("rightArrow", px - 26, py - 18, 52, 36, accent(deck, i), adj=(44000, 52000), rot=turn, name="Arrow")
    for i, (item, (px, py)) in enumerate(zip(items, at)):
        a = accent(deck, i)
        c = on(deck, a)
        d.round(px - bw / 2, py - bh / 2, bw, bh, deck.look["corner"] or 0.01, a, name="Box")
        top = py - (hh + th + 2) / 2
        d.text(px - bw / 2 + 16, top, bw - 32, hh, item["head"], hs, c, al="ctr", font="head", b=deck.look["bold"] or None, name="Heading")
        if item.get("text"):
            d.text(px - bw / 2 + 16, top + hh + 2, bw - 32, th, item["text"], ts, c, al="ctr")
    if s.get("middle"):
        mw = min(w - 2 * bw - 60, 300)
        d.text(cx - mw / 2, cy - 50, mw, 100, s["middle"], 22, "tx1", al="ctr", anchor="ctr", font="head", name="Middle")


def board(deck, d, s, x, y, w, h):
    """"items" as boxes of different sizes in a grid of four: "wide" 1 to 4,
    "high" 1 or 2; each a "value" with "text", a "chart", or "head" and "text"."""
    items = s["items"][:10]
    gap = 18
    taken, places = set(), []
    for item in items:
        a, b = max(1, min(4, item.get("wide", 1))), max(1, min(2, item.get("high", 1)))
        r = c = 0
        while c + a > 4 or any((r + i, c + k) in taken for i in range(b) for k in range(a)):
            c += 1
            if c + a > 4:
                r, c = r + 1, 0
        taken |= {(r + i, c + k) for i in range(b) for k in range(a)}
        places.append((r, c, a, b))
    rows = max(r + b for r, c, a, b in places)
    cw, rh = (w - 3 * gap) / 4, min(260, (h - gap * (rows - 1)) / rows)
    pad = 20
    inner = lambda p: (p[2] * (cw + gap) - gap - 2 * pad, p[3] * (rh + gap) - gap - 2 * pad)
    hs = min([whole(deck, [i], "head", inner(p)[0], 18, 12, 52)[0] for i, p in zip(items, places) if i.get("head")] + [18])
    vs = min([whole(deck, [i], "value", inner(p)[0], 44, 18, inner(p)[1] * 0.5)[0] for i, p in zip(items, places) if i.get("value")] + [44])
    from recipe import tall
    def body(i, p, z):
        used = (tall(i["value"], inner(p)[0], vs, deck.head, True) + 4 if i.get("value") else 0) + (tall(i["head"], inner(p)[0], hs, deck.head, True) + 6 if i.get("head") else 0)
        return used + tall(i.get("text", ""), inner(p)[0], z, deck.body, False, 1, 3) <= inner(p)[1] + 4
    ts = 18
    while ts > 12 and not all(body(i, p, ts) for i, p in zip(items, places) if not i.get("chart")):
        ts -= 1
    for n, (item, p) in enumerate(zip(items, places)):
        r, c, a, b = p
        px, py, (iw, ih) = x + c * (cw + gap), y + r * (rh + gap), inner(p)
        full = item.get("strong")
        ink = "tx1"
        if full:
            col = deck.look["accent"]
            d.round(px, py, iw + 2 * pad, ih + 2 * pad, deck.look["corner"], col, name="Box") if deck.look["corner"] else d.rect(px, py, iw + 2 * pad, ih + 2 * pad, col, name="Box")
            ink = on(deck, col)
        else:
            ink = panel(deck, d, px, py, iw + 2 * pad, ih + 2 * pad, 0)
        ty = py + pad
        if item.get("head"):
            hh = tall(item["head"], iw, hs, deck.head, True)
            d.text(px + pad, ty, iw, hh, item["head"], hs, ink, font="head", b=deck.look["bold"] or None, name="Heading")
            ty += hh + 6
        if item.get("chart"):
            chart(deck, d, item["chart"] | dict(size=13), px + pad - 6, ty, iw + 12, py + pad + ih - ty + 6)
            continue
        if item.get("value"):
            vh = tall(item["value"], iw, vs, deck.head, True)
            c_ = ink if full else deck.ink(d, deck.look["accent"], px + pad, ty, iw, vh, vs)
            d.text(px + pad, ty, iw, vh, item["value"], vs, c_, font="head", anchor="ctr", name="Value")
            ty += vh + 4
        if item.get("text"):
            d.text(px + pad, ty, iw, py + pad + ih - ty, [Para(t, sz=ts, color=ink, after=3) for t in item["text"].split("\n")], ts, ink)


STYLES = dict(lines=["{9D7B26C5-4107-4FEC-AEDC-1716B250A1EF}", "{3B4B98B0-60AC-42C2-AFA5-B58CD77FA1E5}", "{0E3FDE45-AF77-4B5C-9715-49D594BDF05E}"],
              header=["{7E9639D4-E3E2-4D34-9284-5A2195B3D0D7}", "{69012ECD-51FC-41F1-AA8D-1B2483CD663E}", "{72833802-FEF1-4C79-8D5D-14CF1EAF98D9}"],
              grid=["{616DA210-FB5B-4158-B5E0-FEB733F419BA}", "{BC89EF96-8CEA-46FF-86C4-4CE0E7609802}", "{5DA37D80-6434-44D0-A028-1B22A696006F}"])


def table(deck, d, s, x, y, w, h):
    """"rows" of text, the first with the names of the columns; "total": the
    last is a sum. Columns of numbers stand at the right."""
    from recipe import lines_of, wide

    rows = [[str(c) for c in r][:8] for r in s["rows"][:12]]
    cols = max(len(r) for r in rows)
    rows = [r + [""] * (cols - len(r)) for r in rows]
    long = [min(26, max(6, *(wide(r[c], deck.body, True) for r in rows))) for c in range(cols)]
    widths = [w * v / sum(long) for v in long]
    figures = lambda t: t and sum(c.isdigit() or c in ".,%+-–$€" for c in t.replace(" ", "")) >= len(t.replace(" ", "")) * 0.6
    al = ["r" if c and all(figures(r[c]) or not r[c] for r in rows[1:]) else "l" for c in range(cols)]
    size = 20
    from recipe import FONTS
    high = max(FONTS.get(deck.body, (1, 1.3))[1], 1.42 if deck.lang == "ne-NP" else 0)
    def needs(z):
        return [max(lines_of(r[c], widths[c] - 20, z, deck.body, True) for c in range(cols)) * z * high * 4 / 3 + 10 for r in rows]
    while size > 9 and sum(max(n, h / len(rows) * 0.5) for n in needs(size)) > h:
        size -= 1
    height = max(max(needs(size)), min(72, h / len(rows)))
    if height * len(rows) > h:
        height = min(height, h / len(rows))
    d.table(x, y, widths, rows, height, size, STYLES[deck.look["table"]][int(deck.look["accent"][-1]) if deck.look["accent"][-1] in "12" and deck.look["table"] != "lines" else 0], al, last=s.get("total", False))


def chart(deck, d, s, x, y, w, h):
    """"type" (col, colstack, bar, line, area, pie, doughnut), "names" and
    "series": a name and its numbers."""
    series = [(v["name"], v["values"]) for v in s["series"]]
    kind = {"stacked": "colstack"}.get(s.get("type", "col"), s.get("type", "col"))
    if s.get("source"):
        d.text(x, y + h - 24, w, 24, s["source"], 12, "tx2", anchor="b", name="Source")
        h -= 26
    many = len(series) > 1 or kind in ("pie", "doughnut")
    a = int(deck.look["accent"][-1])
    order = [f"accent{(a - 1 + k) % 6 + 1}" for k in range(6)]
    d.chart(x, y, w, h, kind, s["names"], series, colors=order, sz=s.get("size", 16), legend=s.get("legend", "r" if kind in ("pie", "doughnut") else "t") if many else None,
            labels=s.get("labels", not many or kind in ("pie", "doughnut")), fmt=s.get("format", "General"), axis=s.get("axis", many or kind in ("line", "area")), many=s.get("many", False), grid=s.get("axis", many or kind in ("line", "area")))


def picture(deck, d, s, x, y, w, h):
    below = 44 if s.get("text") else 0
    d.round(x, y, w, h - below, deck.look["corner"] or 0.01, "bg2", ("tx1@40", 1.5, "dash"), name="Picture goes here")
    d.icon("image", x + w / 2, y + (h - below) / 2, min(72, (h - below) / 2), "tx1@60", 1.5)
    if below:
        d.text(x, y + h - 38, w, 38, s["text"], 18, "tx2", al="ctr")


BLOCKS = dict(picture=picture, board=board, cards=cards, steps=steps, numbers=numbers, timeline=timeline, plan=plan, list=list_, circle=cycle, table=table, chart=chart)
