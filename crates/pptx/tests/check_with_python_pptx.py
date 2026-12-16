"""Independent producer and reader for ed-pptx.

    python check_with_python_pptx.py make  <folder>  # writes python-pptx.pptx
    python check_with_python_pptx.py check <folder>  # reads the files the Rust test
                                                     # write_samples_for_external_check wrote

Needs python-pptx, in a virtual environment outside the repository.
"""
import os
import sys

PNG = bytes.fromhex(
    "89504E470D0A1A0A0000000D4948445200000001000000010806000000"
    "1F15C4890000000D49444154789C63F8CFC0F01F00050001FF89993D1D0000000049454E44AE426082"
)


def make(folder):
    from pptx import Presentation
    from pptx.chart.data import CategoryChartData
    from pptx.dml.color import RGBColor
    from pptx.enum.chart import XL_CHART_TYPE
    from pptx.enum.dml import MSO_THEME_COLOR
    from pptx.enum.shapes import MSO_CONNECTOR, MSO_SHAPE
    from pptx.enum.text import PP_ALIGN
    from pptx.util import Emu, Pt

    prs = Presentation()
    prs.core_properties.author = ""
    prs.core_properties.last_modified_by = ""

    s = prs.slides.add_slide(prs.slide_layouts[0])
    s.shapes.title.text = "शीर्षक Title"
    s.placeholders[1].text = "subtitle नेपाली"
    s.notes_slide.notes_text_frame.text = "notes one\nnotes two"

    s = prs.slides.add_slide(prs.slide_layouts[1])
    s.shapes.title.text = "Bullets"
    tf = s.placeholders[1].text_frame
    tf.text = "level one"
    p = tf.add_paragraph()
    p.text = "level two क्ष"
    p.level = 1
    p = tf.add_paragraph()
    r = p.add_run()
    r.text = "bold red"
    r.font.bold = True
    r.font.color.rgb = RGBColor(0xC0, 0x00, 0x00)
    r = p.add_run()
    r.text = " link"
    r.hyperlink.address = "https://example.com/"

    s = prs.slides.add_slide(prs.slide_layouts[6])
    tb = s.shapes.add_textbox(Emu(914400), Emu(914400), Emu(3657600), Emu(914400))
    p = tb.text_frame.paragraphs[0]
    p.alignment = PP_ALIGN.CENTER
    r = p.add_run()
    r.text = "Big themed"
    r.font.size = Pt(32)
    r.font.italic = True
    r.font.color.theme_color = MSO_THEME_COLOR.ACCENT_1
    r.font.color.brightness = -0.25
    rect = s.shapes.add_shape(MSO_SHAPE.RECTANGLE, Emu(0), Emu(3000000), Emu(1000000), Emu(500000))
    rect.fill.solid()
    rect.fill.fore_color.rgb = RGBColor(0x12, 0x34, 0x56)
    rect.line.width = Emu(25400)
    rect.line.color.rgb = RGBColor(0xFF, 0x00, 0x00)
    rect.rotation = 30.0
    s.shapes.add_shape(MSO_SHAPE.OVAL, Emu(2000000), Emu(3000000), Emu(800000), Emu(800000))
    s.shapes.add_shape(MSO_SHAPE.ROUNDED_RECTANGLE, Emu(4000000), Emu(3000000), Emu(800000), Emu(400000))
    s.shapes.add_connector(MSO_CONNECTOR.STRAIGHT, Emu(0), Emu(5000000), Emu(3000000), Emu(5000000))
    png = os.path.join(folder, "dot.png")
    with open(png, "wb") as f:
        f.write(PNG)
    pic = s.shapes.add_picture(png, Emu(6000000), Emu(500000), Emu(1000000), Emu(1000000))
    pic.crop_left = 0.1
    s._element.set("show", "0")

    s = prs.slides.add_slide(prs.slide_layouts[5])
    s.shapes.title.text = "Table and chart"
    t = s.shapes.add_table(2, 3, Emu(500000), Emu(1500000), Emu(6000000), Emu(800000)).table
    for r in range(2):
        for c in range(3):
            t.cell(r, c).text = f"r{r}c{c} क्ष"
    t.cell(1, 0).merge(t.cell(1, 1))
    data = CategoryChartData()
    data.categories = ["a", "b"]
    data.add_series("s", (1.0, 2.0))
    s.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, Emu(500000), Emu(3000000), Emu(4000000), Emu(3000000), data)

    prs.save(os.path.join(folder, "python-pptx.pptx"))


def check(folder):
    sys.stdout.reconfigure(encoding="utf-8")
    from pptx import Presentation

    failures = []

    def expect(what, got, want):
        if got != want:
            failures.append(f"{what}: got {got!r}, want {want!r}")

    def texts(prs):
        out = []
        for s in prs.slides:
            row = []
            for sh in s.shapes:
                if sh.has_text_frame:
                    row.append(sh.text_frame.text)
            out.append(row)
        return out

    for name in sorted(os.listdir(folder)):
        if not name.endswith(".pptx") or name.startswith("python-pptx"):
            continue
        path = os.path.join(folder, name)
        try:
            prs = Presentation(path)
        except Exception as e:  # noqa: BLE001
            failures.append(f"{name}: does not open: {e}")
            continue
        print(name, len(prs.slides), "slides", texts(prs))
        expected = os.path.join(folder, name + ".expect")
        if os.path.exists(expected):
            with open(expected, encoding="utf-8") as f:
                for line in f.read().splitlines():
                    kind, _, rest = line.partition(" ")
                    if kind == "slides":
                        expect(f"{name} slide count", len(prs.slides), int(rest))
                    elif kind == "text":
                        index, _, want = rest.partition(" ")
                        got = texts(prs)[int(index)]
                        if not any(want in t for t in got):
                            failures.append(f"{name} slide {index}: {want!r} not in {got!r}")
                    elif kind == "notes":
                        index, _, want = rest.partition(" ")
                        s = prs.slides[int(index)]
                        got = s.notes_slide.notes_text_frame.text if s.has_notes_slide else None
                        expect(f"{name} notes {index}", got, want.replace("\\n", "\n"))
    if failures:
        print("\n".join(failures))
        sys.exit(1)
    print("ok")


if __name__ == "__main__":
    {"make": make, "check": check}[sys.argv[1]](sys.argv[2])
