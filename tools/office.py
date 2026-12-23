"""Opens a file in the real Word, Excel or PowerPoint and says what they make of it.

  python tools/office.py out.docx                    opened clean, had to be repaired, was refused
                                                     even so, or crashed the app
  python tools/office.py out.xlsx --save back.xlsx   saves it again from there
  python tools/office.py out.pptx --pdf out.pdf      and as PDF
  python tools/office.py out.docx --run look.ps1     runs your PowerShell in between, called with
                                                     the app and the open document: param($app, $doc);
                                                     what it writes is printed, changes are saved
  --clean                                            takes names of persons out of what is saved: for
                                                     files that go into the repository
  --limit 60                                         seconds for opening and all the rest (default 90)

Several files in one go are fine without --save and --pdf. One app runs at a
time; whoever asks meanwhile waits for his turn. It works on a copy of the file,
without a window, and only ever ends the process it started. PowerPoint runs
once only: when the user has it open, the answer is "busy" (2).
Ends with 0 when every file opened clean, 1 when not, 2 when it was not tried.
"""

import argparse
import msvcrt
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

KINDS = {
    ".docx": "word", ".docm": "word", ".dotx": "word", ".doc": "word", ".rtf": "word",
    ".xlsx": "excel", ".xlsm": "excel", ".xltx": "excel", ".xls": "excel", ".csv": "excel",
    ".pptx": "powerpoint", ".pptm": "powerpoint", ".potx": "powerpoint", ".ppsx": "powerpoint", ".ppt": "powerpoint",
}
PROGRAM = dict(word="WINWORD.EXE", excel="EXCEL.EXE", powerpoint="POWERPNT.EXE")
LOCK = Path(tempfile.gettempdir()) / "nexis-office.lock"
HIDDEN = 0x08000000

DRIVER = r"""
param([string]$Kind, [string]$Source, [string]$Save, [string]$Pdf, [string]$Run, [string]$Clean, [string]$Program)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
function Say([string]$what, [string]$text) { [Console]::Out.WriteLine("@@$what " + ($text -replace '\s+', ' ')); [Console]::Out.Flush() }
function Ids { @(Get-Process -Name $Program -ErrorAction SilentlyContinue | ForEach-Object { $_.Id }) }
Add-Type -Namespace Nexis -Name Window -MemberDefinition '[DllImport("user32.dll")] public static extern int GetWindowThreadProcessId(IntPtr window, out int id);'
$app = $null; $doc = $null
$there = Ids
# Its process: by its window, or the only one that is new.
function Started([int]$window) {
    $id = 0
    if ($window) { [void][Nexis.Window]::GetWindowThreadProcessId([IntPtr]$window, [ref]$id) }
    else { $new = @(Ids | Where-Object { $there -notcontains $_ }); if ($new.Count -eq 1) { $id = $new[0] } }
    # For the next run, should this one be killed before it can close the app.
    if ($id -and $there -notcontains $id) { [IO.File]::WriteAllText("$PSScriptRoot\started", "$id " + (Get-Process -Id $id).StartTime.ToFileTimeUtc()) }
    Say 'started' "$id"
    $script:own = $id
}
# Opening failed: is the app still there to try with repair?
function Again([string]$why) {
    if ($own) {
        Start-Sleep -Milliseconds 700
        if (-not (Get-Process -Id $own -ErrorAction SilentlyContinue)) { Say 'crashed' $why; throw $why }
    }
    Say 'repaired' $why
}
$step = 'start'
try {
    if ($Kind -eq 'word') {
        $app = New-Object -ComObject Word.Application
        $app.Visible = $false; $app.DisplayAlerts = 0
        $app.AutomationSecurity = 3
        Started 0
        $step = 'open'
        # FileName, ConfirmConversions, ReadOnly, AddToRecentFiles, ..., OpenAndRepair (13th)
        $m = [Type]::Missing
        try { $doc = $app.Documents.Open($Source, $false, $false, $false, $m, $m, $m, $m, $m, $m, $m, $false, $false) }
        catch { Again $_.Exception.Message
            $doc = $app.Documents.Open($Source, $false, $false, $false, $m, $m, $m, $m, $m, $m, $m, $false, $true) }
        $caption = $doc.ActiveWindow.Caption
        Say 'about' ("{0} pages, {1} paragraphs, {2} tables" -f $doc.ComputeStatistics(2), $doc.Paragraphs.Count, $doc.Tables.Count)
    } elseif ($Kind -eq 'excel') {
        $app = New-Object -ComObject Excel.Application
        $app.Visible = $false; $app.DisplayAlerts = $false; $app.AskToUpdateLinks = $false
        $app.AutomationSecurity = 3
        Started $app.Hwnd
        $step = 'open'
        try { $doc = $app.Workbooks.Open($Source, 0) }
        catch { Again $_.Exception.Message
            # Excel does not take [Type]::Missing here, so by name.
            $doc = [System.__ComObject].InvokeMember('Open', 'InvokeMethod', $null, $app.Workbooks, @($Source, 0, 1), $null, $null, [string[]]@('Filename', 'UpdateLinks', 'CorruptLoad')) }
        $caption = $doc.Windows.Item(1).Caption
        Say 'about' ("{0} sheets, first {1}!{2}" -f $doc.Sheets.Count, $doc.Sheets.Item(1).Name, $(try { $doc.Sheets.Item(1).UsedRange.Address($false, $false) } catch { '' }))
    } else {
        $app = New-Object -ComObject PowerPoint.Application
        $app.DisplayAlerts = 1
        $app.AutomationSecurity = 3
        Started 0
        $step = 'open'
        try { $doc = $app.Presentations.Open($Source, 0, 0, 0) }
        catch { Again $_.Exception.Message
            $doc = $app.Presentations.Open2007($Source, 0, 0, 0, -1) }
        $caption = $doc.Name
        $shapes = 0; foreach ($s in $doc.Slides) { $shapes += $s.Shapes.Count }
        Say 'about' ("{0} slides, {1} shapes" -f $doc.Slides.Count, $shapes)
    }
    Say 'caption' $caption
    if ($Run) { $step = 'your script'; & $Run $app $doc | Out-String -Width 4000 | ForEach-Object { [Console]::Out.Write($_) } }
    if ($Clean) { $doc.RemovePersonalInformation = $true }
    if ($Save) { $step = 'save'; if ($Kind -eq 'word') { $doc.SaveAs2($Save) } elseif ($Kind -eq 'excel') { $doc.SaveAs($Save) } else { $doc.SaveCopyAs($Save) } }
    if ($Pdf) {
        $step = 'pdf'
        if ($Kind -eq 'word') { $doc.ExportAsFixedFormat($Pdf, 17) }
        elseif ($Kind -eq 'excel') { $doc.ExportAsFixedFormat(0, $Pdf) }
        else { $doc.SaveCopyAs($Pdf, 32) }
    }
    Say 'done' ''
} catch {
    Say 'failed' ("${step}: " + $_.Exception.Message)
} finally {
    try { if ($Kind -eq 'word') { if ($doc) { $doc.Close(0) }; $app.Quit(0) } elseif ($Kind -eq 'excel') { if ($doc) { $doc.Close($false) }; $app.Quit() } else { if ($doc) { $doc.Close() }; $app.Quit() } } catch {}
}
"""


def running(program):
    """The processes of this program: id -> command line."""
    query = f"Get-CimInstance Win32_Process -Filter \"Name='{program}'\" | ForEach-Object {{ \"$($_.ProcessId)`t$($_.CommandLine)\" }}"
    got = subprocess.run(
        ["powershell", "-NoProfile", "-Command", query], capture_output=True, encoding="utf-8", errors="replace",
        creationflags=HIDDEN,
    )
    return {int(l.split("\t")[0]): l.split("\t", 1)[1] for l in got.stdout.splitlines() if "\t" in l}


class Turn:
    """One at a time. The system gives the lock back when a process dies."""

    def __enter__(self):
        self.file, said = open(LOCK, "a+"), False
        while True:
            try:
                self.file.seek(0)
                msvcrt.locking(self.file.fileno(), msvcrt.LK_NBLCK, 1)
                return self
            except OSError:
                if not said:
                    print("waiting for another agent that uses Office ...", flush=True)
                    said = True
                time.sleep(1)

    def __exit__(self, *_):
        self.file.seek(0)
        msvcrt.locking(self.file.fileno(), msvcrt.LK_UNLCK, 1)
        self.file.close()


def repair_logs():
    """Excel writes one of these for each file it repairs."""
    found = {}
    for path in Path(tempfile.gettempdir()).glob("error*.xml"):
        found[path] = path.stat().st_mtime
    return found


def listen(pipe, out, said):
    for line in pipe:
        if line.startswith("@@"):
            word, _, text = line[2:].rstrip().partition(" ")
            said[word] = text
        else:
            out.append(line.rstrip())


def end(process):
    subprocess.run(["taskkill", "/F", "/PID", str(process)], capture_output=True, creationflags=HIDDEN)


def leftovers(now):
    """Ends the apps of runs that were killed. Whoever has the turn is the only one running."""
    for note in Path(tempfile.gettempdir()).glob("nexis-office-*/started"):
        if note.parent == now:
            continue
        process, at = note.read_text(encoding="utf-8").split()
        query = f"(Get-Process -Id {int(process)} -ErrorAction SilentlyContinue).StartTime.ToFileTimeUtc()"
        got = subprocess.run(["powershell", "-NoProfile", "-Command", query], capture_output=True, text=True, creationflags=HIDDEN)
        if got.stdout.strip() == at:
            end(process)
            time.sleep(1)
        shutil.rmtree(note.parent, ignore_errors=True)


def look(file, args, folder):
    """Gives (verdict, lines to print)."""
    leftovers(folder)
    kind = KINDS[file.suffix.lower()]
    program = PROGRAM[kind]
    before = running(program)
    if kind == "powerpoint" and before:
        return "busy", ["PowerPoint is open already and runs only once; not touched"]
    copy, driver = folder / f"in{file.suffix.lower()}", folder / "driver.ps1"
    shutil.copyfile(file, copy)
    driver.write_text(DRIVER, encoding="utf-8-sig")
    save = folder / f"saved{Path(args.save).suffix.lower()}" if args.save else ""
    pdf = folder / "saved.pdf" if args.pdf else ""
    logs = repair_logs()
    cmd = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(driver), "-Kind", kind, "-Program", Path(program).stem]
    cmd += ["-Source", str(copy)]
    for name, value in (("Save", save), ("Pdf", pdf), ("Run", args.run and Path(args.run).resolve()), ("Clean", args.clean and "1")):
        if value:
            cmd += [f"-{name}", str(value)]
    p = subprocess.Popen(
        cmd, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding="utf-8",
        errors="replace", creationflags=HIDDEN,
    )
    # Read as it comes: when an app hangs, its process must be known.
    out, said = [], {}
    reader = threading.Thread(target=listen, args=(p.stdout, out, said), daemon=True)
    reader.start()
    reader.join(args.limit)
    late = reader.is_alive()
    own = int(said.get("started") or 0)
    if own in before:
        own = 0
    if not late:
        p.wait()
        for _ in range(5):
            if not own or own not in running(program):
                break
            time.sleep(1)
        else:
            end(own)
    else:
        if own:
            end(own)
        end(p.pid)
        reader.join(10)
    lines = [l for l in out if l.strip()]
    if said.get("about"):
        lines.insert(0, said["about"])
    new = [path for path, at in repair_logs().items() if logs.get(path) != at] if kind == "excel" else []
    for path in new:
        lines.append(path.read_text(encoding="utf-8", errors="replace")[:1500])
        path.unlink(missing_ok=True)
    failure = said.get("failed", "")
    crash = "crashed" in said or any(code in failure for code in ("0x800706BA", "0x800706BE", "0x80010108", "RPC server", "remote procedure call"))
    for made, wanted in ((save, args.save), (pdf, args.pdf)):
        if made and made.exists():
            Path(wanted).resolve().parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(made, wanted)
            lines.append(f"saved {wanted}")
    if crash and own:
        # Windows starts an app that crashed again, with nothing open.
        time.sleep(3)
        for i, line in running(program).items():
            if i not in before and "/restore" in line.lower():
                end(i)
    if late:
        return "timed out", [f"after {args.limit} s", *lines]
    if crash or (own and "done" not in said and not failure):
        return "crashed", [failure, *lines]
    if failure.startswith("open"):
        return "refused", [failure, *lines]
    if failure:
        return "failed", [failure, *lines]
    if new or "repaired" in said or "[" in said.get("caption", "") and "epair" in said["caption"]:
        return "repaired", lines
    return "clean", lines


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("files", nargs="+")
    for name in ("--save", "--pdf", "--run"):
        parser.add_argument(name)
    parser.add_argument("--clean", action="store_true")
    parser.add_argument("--limit", type=int, default=90)
    args = parser.parse_args()
    files = [Path(f).resolve() for f in args.files]
    for f in files:
        if not f.is_file() or f.suffix.lower() not in KINDS:
            print(f"{f}: not there, or not a file of Office")
            return 2
    if len(files) > 1 and (args.save or args.pdf):
        parser.error("--save and --pdf take one file")
    codes = []
    for f in files:
        with Turn(), tempfile.TemporaryDirectory(prefix="nexis-office-", ignore_cleanup_errors=True) as folder:
            verdict, lines = look(f, args, Path(folder))
        print(f"{verdict}: {f.name}")
        print("".join(f"  {line}\n" for line in lines), end="", flush=True)
        codes.append({"clean": 0, "busy": 2}.get(verdict, 1))
    return 1 if 1 in codes else max(codes)


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(main())
