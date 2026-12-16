"""Independent producer and reader for ed-docx.

    python check_with_python_docx.py make  <folder>  # writes python-docx.docx
    python check_with_python_docx.py check <folder>  # reads the files the Rust test
                                                     # write_samples_for_external_check wrote

Needs python-docx, in a virtual environment outside the repository.
"""
import os
import sys

PNG = bytes.fromhex(
    "89504E470D0A1A0A0000000D4948445200000001000000010806000000"
    "1F15C4890000000D49444154789C63F8CFC0F01F00050001FF89993D1D0000000049454E44AE426082"
)


def make(folder):
    import docx
    from docx.enum.text import WD_BREAK
    from docx.shared import Pt, RGBColor, Inches

    d = docx.Document()
    d.core_properties.author = ""
    d.add_heading("शीर्षक Heading", level=1)
    p = d.add_paragraph("Plain ")
    r = p.add_run("bold नेपाली")
    r.bold = True
    r = p.add_run(" italic red")
    r.italic = True
    r.font.color.rgb = RGBColor(0xC0, 0x00, 0x00)
    r.font.size = Pt(14)
    p.add_run("\ttab")
    p = d.add_paragraph("  spaced  😀")
    p.add_run().add_break(WD_BREAK.LINE)
    p.add_run("after break")
    d.add_paragraph("bullet one", style="List Bullet")
    d.add_paragraph("bullet two", style="List Bullet")
    d.add_paragraph("number one", style="List Number")
    d.add_paragraph("number two", style="List Number")
    t = d.add_table(rows=2, cols=2)
    for i, cell in enumerate(t._cells):
        cell.text = f"cell {i} क्ष"
    png = os.path.join(folder, "dot.png")
    with open(png, "wb") as f:
        f.write(PNG)
    d.add_picture(png, width=Inches(1))
    d.add_paragraph("last")
    d.save(os.path.join(folder, "python-docx.docx"))


def check(folder):
    import docx

    failures = []

    def expect(what, got, want):
        if got != want:
            failures.append(f"{what}: got {got!r}, want {want!r}")

    def texts(d):
        return [p.text for p in d.paragraphs]

    d = docx.Document(os.path.join(folder, "new.docx"))
    t = texts(d)
    expect("new first", t[0], "शीर्षक Title 😀")
    expect("new styles", [p.style.name for p in d.paragraphs[:2]], ["Title", "Heading 1"])
    body = d.paragraphs[2]
    expect("new body text", body.text, "  two spaces\tand tab\nline bold red link x²")
    bold = [r for r in body.runs if r.text == "bold red"]
    expect("new bold run", len(bold), 1)
    if bold:
        expect("new bold", bold[0].bold, True)
        expect("new colour", str(bold[0].font.color.rgb), "C00000")
    expect("new picture", len(d.inline_shapes), 1)
    if d.inline_shapes:
        expect("new picture width", d.inline_shapes[0].width, 914400)
    expect("new lists", [p.style.name for p in d.paragraphs[3:6]], ["List Bullet", "List Number", "List Number"])
    expect("new table", [c.text for c in d.tables[0]._cells], ["r0c0 क्ष", "r0c1 क्ष", "r1c0 क्ष", "r1c1 क्ष"])
    expect("new hyperlink", [h.address for p in d.paragraphs for h in p.hyperlinks], ["https://example.org/?q=a&b"])
    expect("new page", (d.sections[0].page_width, d.sections[0].page_height), (11906 * 635, 16838 * 635))

    d = docx.Document(os.path.join(folder, "edited-fixture.docx"))
    t = texts(d)
    expect("fixture first", t[0], "Report")
    expect("fixture edited", t[1].startswith("Very Plain नमस्ते संसार"), True)
    expect("fixture italic", [r.italic for r in d.paragraphs[1].runs if r.text == "संसार"], [True])
    expect("fixture comment kept", len(d.comments) if hasattr(d, "comments") else 1, 1)
    expect("fixture table", d.tables[0].cell(0, 0).text, "A1!")

    d = docx.Document(os.path.join(folder, "edited-python-docx.docx"))
    t = texts(d)
    expect("python-docx heading", t[0], "शीर्षक Heading edited")
    expect("python-docx bold kept", [r.bold for r in d.paragraphs[1].runs if r.text == "bold नेपाली"], [True])
    expect("python-docx added", t[-1], "added नयाँ")
    expect("python-docx picture", len(d.inline_shapes), 1)

    if os.path.exists(os.path.join(folder, "edited-word.docx")):
        d = docx.Document(os.path.join(folder, "edited-word.docx"))
        expect("word edited", texts(d)[0].endswith(" edited"), True)
        expect("word tables", len(d.tables) >= 1, True)

    if failures:
        print("\n".join(failures))
        sys.exit(1)
    print("python-docx agrees with every checked value")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    {"make": make, "check": check}[sys.argv[1]](sys.argv[2])
