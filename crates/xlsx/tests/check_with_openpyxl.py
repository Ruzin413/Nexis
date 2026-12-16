"""Independent producers and an independent reader for ed-xlsx.

    python check_with_openpyxl.py make  <folder>   # writes openpyxl.xlsx, xlsxwriter.xlsx
    python check_with_openpyxl.py check <folder>   # reads the files the Rust test
                                                   # write_samples_for_external_check wrote

Needs openpyxl and XlsxWriter, in a virtual environment outside the repository.
"""
import os
import sys


def make(folder):
    import openpyxl
    from openpyxl.styles import Font, PatternFill
    import xlsxwriter

    wb = openpyxl.Workbook()
    ws = wb.active
    ws.title = "Sheet A"
    ws["A1"] = "नमस्ते"
    ws["B1"] = 3.25
    ws["C1"] = "emoji 😀"
    ws["A2"] = "=B1*2"
    ws["B2"] = True
    ws["C2"] = "  spaced  "
    ws["A3"] = 1.5
    ws["A3"].font = Font(bold=True, color="FFFF0000")
    ws["A3"].fill = PatternFill("solid", fgColor="FFFFFF00")
    ws["A3"].number_format = "0.000"
    ws.column_dimensions["A"].width = 25
    ws.merge_cells("D4:E5")
    wb.create_sheet("दोस्रो")
    wb.save(os.path.join(folder, "openpyxl.xlsx"))

    book = xlsxwriter.Workbook(os.path.join(folder, "xlsxwriter.xlsx"))
    sheet = book.add_worksheet("Sheet A")
    sheet.write("A1", "नमस्ते")
    sheet.write("B1", 3.25)
    sheet.write("C1", "emoji 😀")
    sheet.write_formula("A2", "=B1*2", None, 6.5)
    sheet.write_boolean("B2", True)
    sheet.write_string("C2", "  spaced  ")
    fmt = book.add_format(
        {"bold": True, "font_color": "#FF0000", "bg_color": "#FFFF00", "num_format": "0.000"}
    )
    sheet.write("A3", 1.5, fmt)
    sheet.set_column(0, 0, 25)
    sheet.insert_textbox("E5", "a text box")
    sheet.conditional_format("B1:B2", {"type": "cell", "criteria": ">", "value": 1, "format": fmt})
    book.add_worksheet("दोस्रो")
    book.close()


def check(folder):
    import openpyxl

    failures = []

    def expect(what, got, want):
        if got != want:
            failures.append(f"{what}: got {got!r}, want {want!r}")

    wb = openpyxl.load_workbook(os.path.join(folder, "edited.xlsx"))
    expect("sheet names", wb.sheetnames, ["Data", "Renamed", "Chart1"])
    ws = wb["Data"]
    expect("A1", ws["A1"].value, 99)
    # openpyxl's shared-string reader leaves _x000D_ undecoded (it only strips
    # x005F_); Excel reads the same cell as a carriage return.
    expect("H8", ws["H8"].value.replace("_x000D_", "\r"), "new नेपाली 😀\r\n_x0041_")
    expect("A3 formula", ws["A3"].value, "=A2*2+$B$1")
    expect("C1 rich text", ws["C1"].value, "Bold and plain")
    expect("E2 bold", ws["E2"].font.b, True)
    expect("E2 fill", ws["E2"].fill.fgColor.rgb, "FFFFFF00")
    expect("E2 format", ws["E2"].number_format, "mm-dd-yy")
    expect("A1 border kept", ws["A1"].border.left.style, "thin")
    expect("A1 alignment kept", ws["A1"].alignment.horizontal, "center")
    expect("merged", [str(r) for r in ws.merged_cells.ranges], ["E3:F4"])
    expect("width", ws.column_dimensions["A"].width, 20.7109375)
    expect("defined name", wb.defined_names["Total"].attr_text, "Data!$A$1:$A$3")
    expect("print area", wb["Renamed"].print_area, "'Renamed'!$A$1:$B$2")
    expect("1904", wb.epoch.year, 1899)

    for name in ["openpyxl.xlsx", "xlsxwriter.xlsx"]:
        wb = openpyxl.load_workbook(os.path.join(folder, "edited-" + name))
        expect(name + " sheets", wb.sheetnames, ["Sheet A", "दोस्रो", "Added"])
        ws = wb["Sheet A"]
        expect(name + " B1", ws["B1"].value, 4.5)
        expect(name + " A1", ws["A1"].value, "नमस्ते")
        expect(name + " C2", ws["C2"].value, "  spaced  ")
        expect(name + " A3 bold", ws["A3"].font.b, True)

    wb = openpyxl.load_workbook(os.path.join(folder, "edited-excel.xlsx"))
    ws = wb["Data"]
    expect("excel B2", ws["B2"].value, 100)
    expect("excel C3", ws["C3"].value, "=B3*3")
    expect("excel C4", ws["C4"].value, "=B4*2")
    expect("excel B3 bold", ws["B3"].font.b, True)
    expect("excel B3 border", ws["B3"].border.left.style, "thin")
    expect("excel D width", ws.column_dimensions["D"].width, 15)

    wb = openpyxl.load_workbook(os.path.join(folder, "structure-excel.xlsx"))
    expect("structure sheets", wb.sheetnames, ["नयाँ नाम", "डेटा 1", "Added"])
    expect("structure Total", wb.defined_names["Total"].attr_text, "'डेटा 1'!$B$7")

    wb = openpyxl.load_workbook(os.path.join(folder, "new.xlsx"))
    ws = wb["Fresh"]
    expect("new A1", ws["A1"].value, "नमस्ते 😀")
    expect("new B1", ws["B1"].value, 0.5)
    expect("new B1 format", ws["B1"].number_format, "0.0%")
    expect("new B1 bold", ws["B1"].font.b, True)
    expect("new B1 colour", ws["B1"].font.color.rgb, "FF0000FF")
    expect("new B1 fill", ws["B1"].fill.fgColor.rgb, "FFFFFF00")
    expect("new C1", ws["C1"].value, "=B1*3")
    expect("new width", ws.column_dimensions["A"].width, 30)

    if failures:
        print("\n".join(failures))
        sys.exit(1)
    print("openpyxl agrees with every checked value")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    {"make": make, "check": check}[sys.argv[1]](sys.argv[2])
