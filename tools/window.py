"""Drives a window of Nexis that nobody sees, without the mouse and keyboard of
the PC: several at once, while the user works.

    python tools/window.py start <nexis.exe> [file] [--data folder] [--size 1366x760] [--clipboard folder] [--fake-ai=empty]
        starts it on a desktop of its own and prints its number. Without --data it
        gets a new, empty folder for its settings. With --clipboard the files in that
        folder are its clipboard: text.txt, html.bin, sheet.xml, picture.png.
        The AI is always the practice one (--fake-ai): the user's keys and services are
        never used. --fake-ai=empty starts without a key or a model.
    python tools/window.py <number> <step> <step> ...
        click=120,60  double=x,y  triple=x,y  right=x,y  move=x,y  wheel=x,y,-3
        drag=x,y>x,y  (each with ctrl+ or shift+ in front: shift+click=300,200)
        press=Bold  presses what is called Bold: a button, tab, entry of an open
              list, field or button of a dialog. press=Tab:Table says the kind,
              press=Table#2 the second one of that name; shift+press and
              right=Name work too
              "Paste (list)" is the arrow of a button that has one, "Font (more)"
              the small one in the corner of a group
        names  prints all that can be pressed now: kind, place, name
              names=font only those with "font" in them
        key=ctrl+b  key=enter  type=text (any language)  wait=500  shot=name.png
        crop=x,y,w,h,name.png (a part, twice as large)  title  close
    python tools/window.py end <number>       ends it, whatever it asks
    python tools/window.py list

At most four are open at once, eight when 2 GB are free: end yours when you
have looked. One without a step for 8 minutes is ended. Each window has a clipboard
of its own; an older Nexis that would use the one of the PC is refused Ctrl+C, X
and V, and it has no names either. Smoothness and typing speed cannot be measured
here: nothing is shown on the screen. What has no name yet, like the menus of a
sheet, is pressed by its place; `.named("...")` in ed_ui::names gives it one.

The places are those in the picture of the whole window. After every step it
waits until the window has answered. Exit code 1: the window is gone, or a step
could not be done.
"""
import ctypes
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from ctypes import wintypes as w
from pathlib import Path

DESKTOP = "NexisTest"
FEW, MOST, FORGOTTEN = 4, 8, 480
KEPT = Path(__file__).resolve().parent.parent / "target" / "checks" / "windows"

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)
ENUM = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)


def declare(dll, name, result, *arguments):
    function = getattr(dll, name)
    function.restype, function.argtypes = result, arguments
    return function


CreateDesktop = declare(user32, "CreateDesktopW", w.HANDLE, w.LPCWSTR, w.LPCWSTR, w.LPVOID, w.DWORD, w.DWORD, w.LPVOID)
SetThreadDesktop = declare(user32, "SetThreadDesktop", w.BOOL, w.HANDLE)
EnumDesktopWindows = declare(user32, "EnumDesktopWindows", w.BOOL, w.HANDLE, ENUM, w.LPARAM)
GetWindowThreadProcessId = declare(user32, "GetWindowThreadProcessId", w.DWORD, w.HWND, ctypes.POINTER(w.DWORD))
IsWindowVisible = declare(user32, "IsWindowVisible", w.BOOL, w.HWND)
IsWindow = declare(user32, "IsWindow", w.BOOL, w.HWND)
GetWindowRect = declare(user32, "GetWindowRect", w.BOOL, w.HWND, ctypes.POINTER(w.RECT))
ClientToScreen = declare(user32, "ClientToScreen", w.BOOL, w.HWND, ctypes.POINTER(w.POINT))
GetClassName = declare(user32, "GetClassNameW", ctypes.c_int, w.HWND, w.LPWSTR, ctypes.c_int)
GetWindowText = declare(user32, "GetWindowTextW", ctypes.c_int, w.HWND, w.LPWSTR, ctypes.c_int)
PostMessage = declare(user32, "PostMessageW", w.BOOL, w.HWND, w.UINT, w.WPARAM, w.LPARAM)
SendMessageTimeout = declare(user32, "SendMessageTimeoutW", ctypes.c_ssize_t, w.HWND, w.UINT, w.WPARAM, w.LPARAM,
                             w.UINT, w.UINT, ctypes.POINTER(ctypes.c_size_t))
SetWindowPos = declare(user32, "SetWindowPos", w.BOOL, w.HWND, w.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, w.UINT)
AttachThreadInput = declare(user32, "AttachThreadInput", w.BOOL, w.DWORD, w.DWORD, w.BOOL)
SetKeyboardState = declare(user32, "SetKeyboardState", w.BOOL, ctypes.c_char * 256)
MapVirtualKey = declare(user32, "MapVirtualKeyW", w.UINT, w.UINT, w.UINT)
VkKeyScan = declare(user32, "VkKeyScanW", ctypes.c_short, w.WCHAR)
PrintWindow = declare(user32, "PrintWindow", w.BOOL, w.HWND, w.HDC, w.UINT)
GetDC = declare(user32, "GetDC", w.HDC, w.HWND)
ReleaseDC = declare(user32, "ReleaseDC", ctypes.c_int, w.HWND, w.HDC)
CreateCompatibleDC = declare(gdi32, "CreateCompatibleDC", w.HDC, w.HDC)
CreateCompatibleBitmap = declare(gdi32, "CreateCompatibleBitmap", w.HBITMAP, w.HDC, ctypes.c_int, ctypes.c_int)
SelectObject = declare(gdi32, "SelectObject", w.HGDIOBJ, w.HDC, w.HGDIOBJ)
DeleteObject = declare(gdi32, "DeleteObject", w.BOOL, w.HGDIOBJ)
DeleteDC = declare(gdi32, "DeleteDC", w.BOOL, w.HDC)
GetDIBits = declare(gdi32, "GetDIBits", ctypes.c_int, w.HDC, w.HBITMAP, w.UINT, w.UINT, w.LPVOID, w.LPVOID, w.UINT)

KEYS = {"enter": 13, "esc": 27, "escape": 27, "tab": 9, "space": 32, "back": 8, "backspace": 8, "del": 46, "delete": 46,
        "ins": 45, "home": 36, "end": 35, "pageup": 33, "pagedown": 34, "left": 37, "up": 38, "right": 39, "down": 40,
        "alt": 18, "menu": 93, **{f"f{n}": 111 + n for n in range(1, 13)}}
HELD = {"ctrl": 0x11, "shift": 0x10, "alt": 0x12}
FAR = {33, 34, 35, 36, 37, 38, 39, 40, 45, 46, 93}


CLIPBOARD = {"ctrl+c", "ctrl+x", "ctrl+v", "ctrl+ins", "shift+ins", "shift+del", "shift+delete", "ctrl+shift+v", "ctrl+alt+v"}


class Failed(Exception):
    pass


class Startup(ctypes.Structure):
    _fields_ = [("cb", w.DWORD), ("a", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR), ("rest", w.DWORD * 8),
                ("show", w.WORD), ("b", w.WORD), ("c", w.LPVOID), ("std", w.HANDLE * 3)]


class Process(ctypes.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]


def desktop():
    handle = CreateDesktop(DESKTOP, None, None, 0, 0x10000000, None)
    if not handle or not SetThreadDesktop(handle):
        raise Failed(f"no desktop for the tests: {ctypes.get_last_error()}")
    return handle


def windows(place, pid):
    """The windows of a process, the ones in front first."""
    found, kind = [], ctypes.create_unicode_buffer(40)

    def one(window, _):
        owner = w.DWORD()
        GetWindowThreadProcessId(window, ctypes.byref(owner))
        GetClassName(window, kind, 40)
        if owner.value == pid and IsWindowVisible(window) and kind.value == "Zed::Window":
            found.append(window)
        return True

    EnumDesktopWindows(place, ENUM(one), 0)
    return found


def answered(window, longest=20000):
    result = ctypes.c_size_t()
    return bool(SendMessageTimeout(window, 0, 0, 0, 2, longest, ctypes.byref(result)))


def alive(pid):
    process = kernel32.OpenProcess(0x100000, False, pid)
    if not process:
        return False
    running = kernel32.WaitForSingleObject(w.HANDLE(process), 0) == 0x102
    kernel32.CloseHandle(w.HANDLE(process))
    return running


class Memory(ctypes.Structure):
    _fields_ = [("size", w.DWORD), ("load", w.DWORD), ("all", ctypes.c_uint64), ("free", ctypes.c_uint64),
                ("rest", ctypes.c_uint64 * 5)]


def free():
    """Memory that is free, in MB."""
    state = Memory(size=ctypes.sizeof(Memory))
    kernel32.GlobalMemoryStatusEx(ctypes.byref(state))
    return state.free // 2**20


def opened():
    """The windows that are open, without those that ended or were forgotten."""
    still = []
    for kept in KEPT.glob("*.json"):
        pid = int(kept.stem)
        try:
            if not alive(pid):
                names = json.loads(kept.read_text()).get("names")
                kept.unlink(missing_ok=True)
                if names:
                    Path(names).unlink(missing_ok=True)
            elif time.time() - kept.stat().st_mtime > FORGOTTEN:
                end(pid)
            else:
                still.append(pid)
        except OSError:
            pass
    return still


def start(words):
    exe, file, data, size, clipboard, practice = None, None, None, (1366, 760), "own", "--fake-ai"
    words = list(words)
    while words:
        word = words.pop(0)
        if word == "--data":
            data = Path(words.pop(0)).resolve()
        elif word == "--clipboard":
            clipboard = str(Path(words.pop(0)).resolve())
        elif word == "--size":
            size = tuple(int(n) for n in words.pop(0).split("x"))
        elif word in ("--fake-ai", "--fake-ai=empty"):
            practice = word
        elif word.startswith("--"):
            raise Failed(f"unknown option: {word}")
        elif exe is None:
            exe = Path(word).resolve()
        else:
            file = Path(word).resolve()
    if exe is None or not exe.exists():
        raise Failed("say which nexis.exe to start")
    patience = time.time() + 300
    while len(opened()) >= (MOST if free() > 2000 else FEW):
        if time.time() > patience:
            raise Failed(f"too many windows are open already: {opened()}")
        time.sleep(2)
    data = data or Path(tempfile.mkdtemp(prefix="nexis-window-"))
    data.mkdir(parents=True, exist_ok=True)
    place = desktop()
    KEPT.mkdir(parents=True, exist_ok=True)
    names = KEPT / f"{os.getpid()}-{time.time_ns()}.names"
    os.environ |= {"LOCALAPPDATA": str(data), "NEXIS_CLIPBOARD": clipboard, "NEXIS_SILENT": "1", "NEXIS_NAMES": str(names)}
    startup = Startup(cb=ctypes.sizeof(Startup), desktop=DESKTOP)
    process = Process()
    line = ctypes.create_unicode_buffer(f'"{exe}" {practice}' + (f' "{file}"' if file else ""))
    began = time.time()
    if not kernel32.CreateProcessW(None, line, None, None, False, 0, None, None, ctypes.byref(startup), ctypes.byref(process)):
        raise Failed(f"it does not start: {ctypes.get_last_error()}")
    # Its end is seen by the process handle.
    while time.time() - began < 40:
        shown = windows(place, process.pid)
        if shown:
            SetWindowPos(shown[0], None, 0, 0, size[0], size[1], 0x14)
            answered(shown[0])
            own = b"NEXIS_CLIPBOARD" in exe.read_bytes()
            kept = {"exe": str(exe), "data": str(data), "own": own, "names": str(names)}
            (KEPT / f"{process.pid}.json").write_text(json.dumps(kept))
            print(process.pid)
            print(f"window after {int((time.time() - began) * 1000)} ms, settings in {data}")
            return
        if kernel32.WaitForSingleObject(w.HANDLE(process.process), 20) == 0:
            raise Failed("it ended at once")
    raise Failed("no window after 40 seconds")


def picture(window):
    from PIL import Image

    box = w.RECT()
    GetWindowRect(window, ctypes.byref(box))
    wide, high = box.right - box.left, box.bottom - box.top
    screen = GetDC(None)
    memory, bitmap = CreateCompatibleDC(screen), CreateCompatibleBitmap(screen, wide, high)
    before = SelectObject(memory, bitmap)
    PrintWindow(window, memory, 2)
    head = (ctypes.c_int32 * 10)(40, wide, -high, 1 | 32 << 16, 0, 0, 0, 0, 0, 0)
    bits = ctypes.create_string_buffer(wide * high * 4)
    SelectObject(memory, before)
    GetDIBits(memory, bitmap, 0, high, bits, head, 0)
    DeleteObject(bitmap)
    DeleteDC(memory)
    ReleaseDC(None, screen)
    return Image.frombuffer("RGB", (wide, high), bits, "raw", "BGRX", 0, 1).copy()


class Keyboard:
    """Holds Ctrl, Shift, Alt for the window alone, not for the PC."""

    def __init__(self, window, held):
        self.window, self.held = window, held
        self.thread = GetWindowThreadProcessId(window, None)

    def state(self, down):
        table = (ctypes.c_char * 256)()
        for key in down:
            table[key] = b"\x80"
        SetKeyboardState(table)

    def __enter__(self):
        if self.held:
            AttachThreadInput(kernel32.GetCurrentThreadId(), self.thread, True)
            self.state(self.held)

    def __exit__(self, *_):
        if self.held:
            answered(self.window)
            self.state([])
            AttachThreadInput(kernel32.GetCurrentThreadId(), self.thread, False)


def alt_alone(window):
    """Pressed and let go: Nexis asks for the keys held, so Alt is held for it in between."""
    with Keyboard(window, [0x12]):
        PostMessage(window, 0x104, 0x12, 0x20380001)
        # What is sent overtakes what is posted: the second answer comes after the key.
        answered(window)
        answered(window)
        SetKeyboardState((ctypes.c_char * 256)())
        PostMessage(window, 0x105, 0x12, ctypes.c_int32(0xC0380001).value)


def press(window, held, key):
    if key == 0x12:
        return alt_alone(window)
    alt = 0x12 in held
    scan = MapVirtualKey(key, 0) << 16 | (1 << 24 if key in FAR else 0) | (1 << 29 if alt else 0) | 1
    down, up = (0x104, 0x105) if alt else (0x100, 0x101)
    with Keyboard(window, held):
        PostMessage(window, down, key, scan)
        answered(window)
        PostMessage(window, up, key, ctypes.c_int32(scan | 0xC0000000).value)


def point(window, x, y, screen=False):
    if not screen:
        box, origin = w.RECT(), w.POINT(0, 0)
        GetWindowRect(window, ctypes.byref(box))
        ClientToScreen(window, ctypes.byref(origin))
        x, y = x - (origin.x - box.left), y - (origin.y - box.top)
    return (y & 0xFFFF) << 16 | (x & 0xFFFF)


def pair(text):
    x, y = text.split(",")
    return int(x), int(y)


def seen(kept):
    """What can be pressed now: (kind, x, y, width, height, name)."""
    try:
        lines = Path(kept["names"]).read_text("utf-8").splitlines()
    except (KeyError, OSError):
        return []
    told = (line.split("\t", 5) for line in lines)
    return [(kind, int(x), int(y), int(wide), int(high), name) for kind, x, y, wide, high, name in told]


def find(kept, wanted, patience=3):
    """The place in the window of what is called so; what was drawn last lies on top."""
    kind, _, name = wanted.partition(":")
    if not name or not kind.isalpha():
        kind, name = "", wanted
    name, _, count = name.partition("#")
    plain = lambda text: text.casefold().rstrip(".\u2026").strip()
    until = time.time() + patience
    while True:
        all_of_kind = [one for one in seen(kept) if one[0].casefold() == kind.casefold() or not kind]
        same = [one for one in all_of_kind if plain(one[5]) == plain(name)]
        # On top first; numbers count from the first one drawn.
        if same and (not count or len(same) >= int(count)):
            _, x, y, wide, high, _ = same[int(count) - 1] if count else same[-1]
            return x + wide // 2, y + high // 2
        if time.time() > until:
            near = sorted({f"{one[0]}:{one[5]}" for one in seen(kept) if plain(name) in plain(one[5])})
            raise Failed(f"nothing is called {wanted}" + (f"; there is {', '.join(near[:12])}" if near else ""))
        time.sleep(0.1)


def step(place, pid, text, kept):
    shown = windows(place, pid)
    if not shown:
        raise Failed("the window is gone")
    window = shown[0]
    what, _, rest = text.partition("=")
    *held, what = what.split("+")
    held = [HELD[name] for name in held]
    inside = False
    if what == "press":
        x, y = find(kept, rest)
        what, rest, inside = "click", f"{x},{y}", True
    elif what == "right" and not rest.replace(",", "").isdigit():
        x, y = find(kept, rest)
        rest, inside = f"{x},{y}", True
    if what == "names":
        for one in seen(kept):
            if rest.casefold() in one[5].casefold():
                print(*one[:5], one[5])
    elif what == "wait":
        time.sleep(int(rest) / 1000)
    elif what == "title":
        name = ctypes.create_unicode_buffer(400)
        GetWindowText(window, name, 400)
        print(name.value)
    elif what == "shot":
        picture(window).save(rest)
    elif what == "crop":
        x, y, wide, high, name = rest.split(",", 4)
        x, y, wide, high = int(x), int(y), int(wide), int(high)
        picture(window).crop((x, y, x + wide, y + high)).resize((wide * 2, high * 2)).save(name)
    elif what == "close":
        PostMessage(window, 0x10, 0, 0)
    elif what == "type":
        for unit in memoryview(rest.replace("\n", "\r").encode("utf-16-le")).cast("H"):
            PostMessage(window, 0x102, unit, 1)
    elif what == "key":
        if rest.lower() in CLIPBOARD and not kept.get("own"):
            raise Failed("this Nexis is too old for a clipboard of its own, and that of the PC is the user's")
        *held, name = rest.lower().split("+")
        name = name or "+"
        held = [HELD[one] for one in held]
        key = KEYS.get(name) or VkKeyScan(name)
        if key < 0:
            raise Failed(f"no such key: {name}")
        if key > 255 and 0x10 not in held:
            held.append(0x10)
        press(window, held, key & 0xFF)
    elif what in ("click", "double", "triple", "right", "move"):
        x, y = pair(rest)
        at = (y & 0xFFFF) << 16 | (x & 0xFFFF) if inside else point(window, x, y)
        bits = (4 if 0x10 in held else 0) | (8 if 0x11 in held else 0)
        down, up, button = (0x204, 0x205, 2) if what == "right" else (0x201, 0x202, 1)
        with Keyboard(window, held):
            PostMessage(window, 0x200, bits, at)
            answered(window)
            for _ in range({"move": 0, "double": 2, "triple": 3}.get(what, 1)):
                PostMessage(window, down, bits | button, at)
                answered(window)
                PostMessage(window, up, bits, at)
                answered(window)
    elif what == "drag":
        (x0, y0), (x1, y1) = map(pair, rest.split(">"))
        bits = 1 | (4 if 0x10 in held else 0) | (8 if 0x11 in held else 0)
        with Keyboard(window, held):
            PostMessage(window, 0x200, bits & ~1, point(window, x0, y0))
            PostMessage(window, 0x201, bits, point(window, x0, y0))
            for n in range(1, 13):
                PostMessage(window, 0x200, bits, point(window, x0 + (x1 - x0) * n // 12, y0 + (y1 - y0) * n // 12))
                answered(window)
                time.sleep(0.016)
            PostMessage(window, 0x202, bits & ~1, point(window, x1, y1))
    elif what == "wheel":
        x, y, turns = (int(n) for n in rest.split(","))
        with Keyboard(window, held):
            PostMessage(window, 0x20A, (turns * 120 & 0xFFFF) << 16 | (8 if 0x11 in held else 0), point(window, x, y, True))
    else:
        raise Failed(f"no such step: {text}")
    if what not in ("shot", "crop", "wait", "title", "names") and IsWindow(window):
        if not answered(window):
            raise Failed(f"the window did not answer for 20 seconds after {text}")
        time.sleep(0.12)


def end(pid):
    kept = KEPT / f"{pid}.json"
    if not kept.exists():
        raise Failed(f"{pid} is not a window started here")
    told = json.loads(kept.read_text())
    data = Path(told["data"])
    subprocess.run(["taskkill", "/T", "/F", "/PID", str(pid)], capture_output=True)
    kept.unlink(missing_ok=True)
    if "names" in told:
        Path(told["names"]).unlink(missing_ok=True)
    if data.name.startswith("nexis-window-"):
        time.sleep(0.3)
        shutil.rmtree(data, ignore_errors=True)


def main(words):
    if not words:
        print(__doc__)
        return 2
    user32.SetProcessDPIAware()
    sys.stdout.reconfigure(encoding="utf-8")
    if words[0] == "start":
        start(words[1:])
    elif words[0] == "end":
        for pid in words[1:]:
            end(int(pid))
    elif words[0] == "list":
        for pid in opened():
            print(pid, (KEPT / f"{pid}.json").read_text())
    else:
        place, kept = desktop(), KEPT / f"{words[0]}.json"
        if not kept.exists():
            raise Failed(f"{words[0]} is not a window started here")
        kept.touch()
        told = json.loads(kept.read_text())
        for text in words[1:]:
            step(place, int(words[0]), text, told)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Failed as why:
        print(why)
        sys.exit(1)
