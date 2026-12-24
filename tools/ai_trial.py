"""Lets real models make slides, documents and workbooks, without a window, and puts the results side by side.

    python tools/ai_trial.py <nexis.exe> [--out folder] [--models a,b] [--tasks trek,steps]
    python tools/ai_trial.py <nexis.exe> --tasks report,plan     documents (.docx)
    python tools/ai_trial.py <nexis.exe> --tasks budget,sales    workbooks (.xlsx)
    python tools/ai_trial.py <nexis.exe> --tasks bakery,monsoon,tihar    templates (.potx)
    python tools/ai_trial.py <nexis.exe> --file deck.pptx --ask "Change slide 2: make it shorter"
    python tools/ai_trial.py <nexis.exe> --file bakery.recipe.json --ask "Darker"    changes a template
    python tools/ai_trial.py <nexis.exe> --calls calls.json [--kind docx|xlsx]   plays tool calls back, free of cost

It uses the key "openrouter-test-key" of the Credential Manager, never prints it, and ends
when the credit is gone or --most dollars (default 0.005) are spent. Each trial leaves its
file, what the model saw (.lookN.png), the end (.endN.png) and the talk (.talk.json). Tasks
that are done already are not paid for again: delete their file to repeat them.
"""
import argparse
import datetime
import json
import random
import re
import subprocess
import sys
import time
from pathlib import Path

MODELS = ["google/gemma-4-31b-it:free", "nvidia/nemotron-3.5-super-vl:free", "deepseek/deepseek-v4.1-flash-1214"]
DESIGN = {
    "trek": "Design a new template for a trekking company: title, content with picture, two columns, closing. "
            "Make one short slide of each with real text, so that I can judge it.",
    "steps": "Make one slide that shows how to plant a tree in three steps, nicely laid out.",
    "invite": "नेपालीमा विवाहको निमन्त्रणा पत्रको एउटा स्लाइड बनाउनुहोस्, सुनौलो बुट्टासहित। दुलही सीता, दुलहा राम, मिति २०८३ फागुन ५, स्थान पाटन।",
}
# The template that fits, by a word of its id or name.
CHOICE = {
    "wedding": ("Slides for my cousin's wedding, three slides.", r"event|wedding|कार्यक्रम"),
    "lesson": ("A lesson about photosynthesis for class 8, four slides.", r"lesson|training|पाठ"),
    "numbers": ("Quarterly numbers for my boss: sales 20, 24, 31 and 38 lakh rupees. Three slides.", r"report|business"),
    "program": ("नेपालीमा कार्यक्रमको तालिका बनाउनुहोस्: विद्यालयको वार्षिकोत्सव, बिहान १० देखि दिउँसो ३ बजेसम्म।", r"event|कार्यक्रम"),
}

# Documents.
WORD = {
    "report": "Write a report of two pages for the village council about our tree planting: 40 trees in spring, 120 in autumn, "
              "300 planned for 2027, cost 85 rupees a tree, 9 of 10 trees live. With a cover page, a table of contents and a chart.",
    "plan": "Make a one-page plan for a school picnic on a Friday in March, 60 children, 4 teachers: a schedule as a table, "
            "who does what, what to bring. It should look friendly.",
    "notice": "नेपालीमा खानेपानी बन्द हुने सूचना लेख्नुहोस्: पुस २५ गते बिहान ६ देखि बेलुका ५ बजेसम्म, वडा नं. ४, मर्मतका लागि। एक पृष्ठ, हेर्न सजिलो।",
}

# Workbooks; those with True work on 150 sales made up here.
SHEET = {
    "budget": ("Make a budget for a wedding with 200 guests: food per guest, hall, clothes, music, photos, travel. "
               "The number of guests can change. Show how much each part takes, and what happens with 150 or 300 guests.", False),
    "sales": ("Make a dashboard of these sales for my boss: how much in all, the best shop, sales by month and by product.", True),
    "pivot": ("Which product sells best in which shop? Make a clear overview, and set the list up for printing.", True),
}

# Templates from a sentence (.potx, and the same as .pptx).
TEMPLATE = {
    "bakery": "A warm template for a small bakery in Patan that shows its bread to cafes.",
    "monsoon": "Something for a school talk about the monsoon, dark, with rain, for class 9.",
    "tihar": "नेपालीमा तिहारको कार्यक्रमका लागि रङ्गीन टेम्प्लेट, सयपत्री फूल र दियो जस्तो।",
}


def records(exe, out):
    """A workbook with sales, the same each time."""
    to = out / "records.xlsx"
    if not to.exists():
        chance = random.Random(7)
        rows = [["Date", "Shop", "Product", "Pieces", "Amount"]]
        for day in sorted(chance.randrange(0, 300) for _ in range(150)):
            product, price = chance.choice([("Tea", 180), ("Coffee", 420), ("Honey", 650), ("Spices", 240)])
            pieces = chance.randrange(1, 20)
            date = datetime.date(2026, 1, 1) + datetime.timedelta(days=day)
            rows.append([date.isoformat(), chance.choice(["Patan", "Pokhara", "बुटवल"]), product, pieces, pieces * price])
        out.mkdir(parents=True, exist_ok=True)
        calls = out / "records.json"
        calls.write_text(json.dumps([["set_cells", {"start": "A1", "rows": rows}]]), encoding="utf-8")
        subprocess.run([exe, "--fake-ai", f"--ask={calls}", f"--answer={to}"], timeout=300, check=True)
    return str(to)


def trial(exe, out, model, ask, file=None):
    """What was printed, or None when nothing came of it."""
    out.parent.mkdir(parents=True, exist_ok=True)
    text = out.with_suffix(".txt")
    text.write_text(ask, encoding="utf-8")
    command = [exe, *([file] if file else []), "--fake-ai=account:openrouter-test-key", f"--ask={text}", f"--answer={out}", f"--model={model}"]
    start = time.time()
    try:
        done = subprocess.run(command, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=600)
    except subprocess.TimeoutExpired:
        print("   no end after ten minutes")
        return None
    said = (done.stdout or "") + (done.stderr or "")
    out.with_suffix(".log").write_text(said, encoding="utf-8")
    print(f"   {time.time() - start:.0f} s, exit {done.returncode}")
    return said


def sheet(rows, to):
    """One picture: a row for each task, a column for each model."""
    from PIL import Image, ImageDraw
    wide, high = 480, 420
    columns = max(len(r[1]) for r in rows)
    whole = Image.new("RGB", (columns * (wide + 10), len(rows) * (high + 30)), "white")
    pen = ImageDraw.Draw(whole)
    for y, (task, cells) in enumerate(rows):
        for x, (model, picture) in enumerate(cells):
            at = (x * (wide + 10), y * (high + 30))
            pen.text((at[0] + 4, at[1] + 8), f"{task}: {model}", fill="black")
            if picture.exists():
                small = Image.open(picture).convert("RGB")
                small.thumbnail((wide, high))
                whole.paste(small, (at[0], at[1] + 28))
            else:
                pen.text((at[0] + 4, at[1] + 60), "nothing", fill="red")
    whole.save(to)
    print(to)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("exe")
    p.add_argument("--out", default="target/trial/real")
    p.add_argument("--models", default=",".join(MODELS))
    p.add_argument("--tasks", default=",".join([*DESIGN, *CHOICE]))
    p.add_argument("--most", type=float, default=0.005)
    p.add_argument("--calls")
    p.add_argument("--kind", default="pptx", choices=["pptx", "docx", "xlsx", "potx"])
    p.add_argument("--file", help="a file to work on, with --ask")
    p.add_argument("--ask")
    a = p.parse_args()
    out = Path(a.out).resolve()
    if a.calls:
        to = out / f"{Path(a.calls).stem}.{a.kind}"
        out.mkdir(parents=True, exist_ok=True)
        command = [a.exe, "--fake-ai", f"--ask={Path(a.calls).resolve()}", f"--answer={to}"]
        return subprocess.run(command, timeout=300).returncode
    spent, rows = 0.0, []
    models = a.models.split(",")
    tasks = [Path(a.file).stem if a.file else "own"] if a.ask else a.tasks.split(",")
    for task in tasks:
        ask, fits = CHOICE.get(task, (DESIGN.get(task, WORD.get(task)), None))
        kind, file = "docx" if task in WORD else "pptx", a.file
        if task in TEMPLATE:
            ask, kind = TEMPLATE[task], "potx"
        if task in SHEET:
            (ask, given), kind = SHEET[task], "xlsx"
            file = records(a.exe, out) if given else None
        if a.ask:
            ask, fits, kind = a.ask, None, a.kind if not a.file else "potx" if a.file.endswith(".json") else Path(a.file).suffix.lstrip(".")
        cells = []
        for model in models:
            short = re.sub(r"[^\w.-]+", "-", model.split("/")[-1])
            to = out / short / f"{task}.{kind}"
            if not to.exists():
                print(f"{task}, {model}")
                said = trial(a.exe, to, model, ask, file) or ""
                cost = re.search(r"cost \$([\d.]+)", said)
                spent += float(cost.group(1)) if cost else 0
                if re.search(r"credit|403|402", said) and "stopped" in said:
                    print(said[-400:], "\nThe credit is gone.")
                    return 2
                if spent > a.most:
                    print(f"${spent:.4f} are spent, that is enough.")
                    return 3
            talk = to.with_suffix(".talk.json")
            if fits and talk.exists():
                used = re.findall(r'use_template.*?template\\*": ?\\*"([^"\\]+)', talk.read_text(encoding="utf-8"), re.S)
                right = bool(used) and re.search(fits, used[0]) is not None
                print(f"   template {used[0] if used else 'none'}: {'right' if right else 'LOOK'}")
            cells.append((short, to.with_suffix(".end1.png")))
        rows.append((task, cells))
    sheet(rows, out / "all.png")
    print(f"spent ${spent:.4f}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
