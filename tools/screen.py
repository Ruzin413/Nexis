"""One at a time in front of the screen.

    python tools/screen.py [--max 120] <command and its words>

Nexis opens menus and lists only in the active window, and two programs that are
clicked at the same time take the focus from each other. So whoever presses
buttons in a real window does it through this: it waits for its turn, runs the
command and ends with its exit code. Keep a turn short: at most 240 seconds.
"""
import os
import subprocess
import sys
import time
from pathlib import Path

TURN = Path(__file__).resolve().parent.parent / "target" / "checks" / "screen"
LONGEST = 240
PATIENCE = 1200


def take():
    start = time.time()
    while time.time() - start < PATIENCE:
        try:
            handle = os.open(TURN, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
            os.write(handle, str(os.getpid()).encode())
            os.close(handle)
            return True
        except OSError:
            pass
        try:
            # Left behind by one that was ended.
            if time.time() - TURN.stat().st_mtime > LONGEST + 20:
                TURN.unlink()
        except OSError:
            pass
        time.sleep(0.4)
    return False


def main(words):
    longest = 120
    if words[:1] == ["--max"]:
        longest, words = min(int(words[1]), LONGEST), words[2:]
    if not words:
        print(__doc__)
        return 2
    if not take():
        print("The screen was not free for 20 minutes.")
        return 3
    try:
        return subprocess.run(words, timeout=longest).returncode
    except subprocess.TimeoutExpired:
        print(f"Ended after {longest} seconds. A window it opened may still be there: close your own.")
        return 4
    finally:
        TURN.unlink(missing_ok=True)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
