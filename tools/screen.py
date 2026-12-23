"""One at a time in front of the screen, and never while the user is there.

    python tools/screen.py [--max 120] <command and its words>

Nexis opens menus and lists only in the active window, and two programs that are
clicked at the same time take the focus from each other. So whoever presses
buttons in a real window does it through this: it waits for its turn, runs the
command and ends with its exit code. Keep a turn short: at most 240 seconds.

The PC belongs to the user. A turn starts only when nobody touched mouse or
keyboard for two minutes and no film or game fills the screen; it ends at once,
with the programs it started, when somebody does. Exit codes of its own: 3 no
turn in 20 minutes, 4 too long, 5 the user is at the PC (do something else and
ask again later).
"""
import ctypes
import os
import subprocess
import sys
import threading
import time
from ctypes import wintypes
from pathlib import Path

CHECKS = Path(__file__).resolve().parent.parent / "target" / "checks"
TURN, OURS = CHECKS / "screen", CHECKS / "screen-last"
LONGEST = 240
PATIENCE = 1200
AWAY = 120
# So many pixels of a real mouse are more than a shaking table.
MOVED = 12

user32 = ctypes.WinDLL("user32")
kernel32 = ctypes.WinDLL("kernel32")
HOOK = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, ctypes.c_int, wintypes.WPARAM, wintypes.LPARAM)
user32.SetWindowsHookExW.argtypes = (ctypes.c_int, HOOK, wintypes.HINSTANCE, wintypes.DWORD)
user32.SetWindowsHookExW.restype = wintypes.HHOOK
user32.CallNextHookEx.argtypes = (wintypes.HHOOK, ctypes.c_int, wintypes.WPARAM, wintypes.LPARAM)
user32.CallNextHookEx.restype = ctypes.c_ssize_t
user32.UnhookWindowsHookEx.argtypes = (wintypes.HHOOK,)
kernel32.GetModuleHandleW.argtypes = (wintypes.LPCWSTR,)
kernel32.GetModuleHandleW.restype = wintypes.HMODULE


class LastInput(ctypes.Structure):
    _fields_ = [("size", wintypes.UINT), ("time", wintypes.DWORD)]


class Mouse(ctypes.Structure):
    _fields_ = [("pt", wintypes.POINT), ("data", wintypes.DWORD), ("flags", wintypes.DWORD)]


class Key(ctypes.Structure):
    _fields_ = [("code", wintypes.DWORD), ("scan", wintypes.DWORD), ("flags", wintypes.DWORD)]


def since(tick):
    """Seconds since a value of the PC's clock, which starts again every 49 days."""
    return ((kernel32.GetTickCount() - tick) & 0xFFFFFFFF) / 1000


def user_is_there():
    state = ctypes.c_int(0)
    # 2, 3, 4: something fills the screen, a game, a presentation.
    if ctypes.windll.shell32.SHQueryUserNotificationState(ctypes.byref(state)) == 0 and state.value in (2, 3, 4):
        return True
    last = LastInput(ctypes.sizeof(LastInput), 0)
    user32.GetLastInputInfo(ctypes.byref(last))
    quiet = since(last.time & 0xFFFFFFFF)
    if quiet >= AWAY:
        return False
    try:
        # The last key was our own, of the turn before.
        ours = since(int(OURS.read_text()))
        return quiet < ours - 0.5
    except (OSError, ValueError):
        return True


class Watch:
    """Tells real keys and mouse moves from those the tests send."""

    def __init__(self, touched):
        self.touched, self.way, self.at, self.thread = touched, 0, None, None
        self.ready = threading.Event()
        self.worker = threading.Thread(target=self.run, daemon=True)
        self.worker.start()
        self.ready.wait(5)

    def run(self):
        self.thread = kernel32.GetCurrentThreadId()
        mouse, key = HOOK(self.mouse), HOOK(self.key)
        here = kernel32.GetModuleHandleW(None)
        hooks = [user32.SetWindowsHookExW(14, mouse, here, 0), user32.SetWindowsHookExW(13, key, here, 0)]
        self.ready.set()
        message = wintypes.MSG()
        while user32.GetMessageW(ctypes.byref(message), None, 0, 0) > 0:
            pass
        for hook in filter(None, hooks):
            user32.UnhookWindowsHookEx(hook)

    def mouse(self, code, what, where):
        if code >= 0:
            event = ctypes.cast(where, ctypes.POINTER(Mouse)).contents
            if not event.flags & 3:
                x, y = event.pt.x, event.pt.y
                if what != 0x200:
                    self.touched.set()
                elif self.at:
                    self.way += abs(x - self.at[0]) + abs(y - self.at[1])
                    if self.way > MOVED:
                        self.touched.set()
                self.at = (x, y)
            else:
                self.at = None
        return user32.CallNextHookEx(None, code, what, where)

    def key(self, code, what, where):
        if code >= 0 and not ctypes.cast(where, ctypes.POINTER(Key)).contents.flags & 0x12:
            self.touched.set()
        return user32.CallNextHookEx(None, code, what, where)

    def end(self):
        user32.PostThreadMessageW(self.thread, 0x12, 0, 0)
        self.worker.join(2)


def take():
    """0 when it is our turn, else the exit code."""
    start = time.time()
    there = False
    while time.time() - start < PATIENCE:
        there = user_is_there()
        if there:
            time.sleep(2)
            continue
        try:
            handle = os.open(TURN, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
            os.write(handle, str(os.getpid()).encode())
            os.close(handle)
            if not user_is_there():
                return 0
            TURN.unlink(missing_ok=True)
            continue
        except OSError:
            pass
        try:
            # Left behind by one that was ended.
            if time.time() - TURN.stat().st_mtime > LONGEST + 20:
                TURN.unlink()
        except OSError:
            pass
        time.sleep(0.4)
    return 5 if there else 3


def run(words, longest):
    touched = threading.Event()
    watch = Watch(touched)
    try:
        child = subprocess.Popen(words)
        end = time.time() + longest
        while child.poll() is None:
            if touched.wait(0.05) or time.time() > end:
                subprocess.run(["taskkill", "/T", "/F", "/PID", str(child.pid)], capture_output=True)
                if touched.is_set():
                    print("The user came back to the PC: ended at once, nothing of this turn counts. Ask again later.")
                    return 5
                print(f"Ended after {longest} seconds, with what it started.")
                return 4
        return child.returncode
    finally:
        watch.end()
        if not touched.is_set():
            OURS.write_text(str(kernel32.GetTickCount() & 0xFFFFFFFF))


def main(words):
    longest = 120
    if words[:1] == ["--max"]:
        longest, words = min(int(words[1]), LONGEST), words[2:]
    if not words:
        print(__doc__)
        return 2
    refused = take()
    if refused:
        print({3: "The screen was not free for 20 minutes.",
               5: "The user is working at the PC. Do something that needs no window and ask again later."}[refused])
        return refused
    try:
        return run(words, longest)
    finally:
        TURN.unlink(missing_ok=True)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
