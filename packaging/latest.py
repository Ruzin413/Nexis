"""Writes latest.json, which tells an installed Nexis what the newest version
is, and packs the program for it.

    python latest.py FOLDER BUILD COMMIT DATE      the commit message is in $MESSAGE
"""

import gzip
import hashlib
import json
import os
import re
import sys
from pathlib import Path


def news(message):
    """Three lines of what is new: those of the message, or the parts of its only one."""
    lines = [line.strip(" \t\r*-") for line in message.split("\n")]
    # Not who wrote it, as in "Co-authored-by: ...".
    lines = [line for line in lines if line and not re.match(r"\w+(-\w+)+: ", line)]
    if len(lines) == 1:
        lines = lines[0].split("; ")
    return [(line[0].upper() + line[1:])[:160] for line in lines[:3] if line]


def about(name, data):
    return {"name": name, "size": len(data), "sha256": hashlib.sha256(data).hexdigest()}


def main(folder, build, commit, date):
    folder = Path(folder)
    program = (folder / "nexis.exe").read_bytes()
    # No name and no time in it: Nexis reads the plain ten bytes at its head.
    packed = gzip.compress(program, 9, mtime=0)
    (folder / "nexis.exe.gz").write_bytes(packed)
    whole = about("nexis.exe", program)
    files = [path for path in sorted(folder.iterdir()) if path.name != "latest.json"]
    latest = {
        "build": int(build),
        "commit": commit[:8],
        "date": date,
        "news": news(os.environ.get("MESSAGE", "")),
        "program": {
            **about("nexis.exe.gz", packed),
            "unpacked_size": whole["size"],
            "unpacked_sha256": whole["sha256"],
        },
        "files": [about(path.name, path.read_bytes()) for path in files],
    }
    text = json.dumps(latest, ensure_ascii=False, indent=2)
    (folder / "latest.json").write_text(text + "\n", encoding="utf-8")


main(*sys.argv[1:])
