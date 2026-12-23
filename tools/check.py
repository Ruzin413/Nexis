"""The one place where Nexis is built and tested.

Several agents work in this checkout. Each asks here instead of calling cargo.
One queue takes every question that waits, builds once for all of them, and
always with the same library features: another choice of `-p` crates makes cargo
compile GPUI and everything above it once more.

It does not build in the checkout but in a copy of it (TREE below), so that a
crate somebody is in the middle of only stops its own author: for all others the
copy gets the last version of that crate that compiled with the rest (the base).
Crates with several authors are divided into parts (PARTS below), each with its
own version. Who asks is known by the thread, or said with --mine. The files of
all versions are in git's store; nothing is ever committed.

  python tools/check.py test ed-docx ed-model        build and test these crates
  python tools/check.py test ed-docx -- refs::       only tests with "refs::" in the name
  python tools/check.py test ed-formula --only names,lib
                                                     only these test programs
  python tools/check.py test ed-formula --only speed -- --include-ignored --nocapture
                                                     a measurement: runs with nothing else running
  python tools/check.py build ed-docx                compile it and its tests, run nothing
  python tools/check.py clippy ed-docx ed-model
  python tools/check.py test ed-app --mine sheet     says whose parts of the shared crates are yours
                                                     (OWNERS below); needed only when the queue takes
                                                     the wrong ones
  python tools/check.py app [ed-docx]                build Nexis; prints the path of a copy to start;
                                                     with your crates as they are now, or not at all
  python tools/check.py example ed-ui preview        the same for an example
  python tools/check.py all                          every test, and clippy, for the newest versions
                                                     that compile and pass; names them as a git tree
  python tools/check.py present                      compiles the files as they are now, without older
                                                     versions, and lists every error by owner; goes first,
                                                     once in three minutes
  python tools/check.py stop                         the integration stop: compiles the files as they are
                                                     now, and from that one tree builds the app and runs all
                                                     tests, doc tests, clippy and the test that presses
                                                     every button; goes before all other questions
  python tools/check.py watch                        waits for changes, then "all"
  python tools/check.py wait                         waits for the next answer to any question of yours.
                                                     After 50 s only one process of each agent waits, for
                                                     all its questions; the others end with 4
  python tools/check.py status                       the last result of every crate
  python tools/check.py clean [--remove]             lists versions of our crates that no build used
                                                     for an hour; --remove deletes them. The queue does
                                                     so by itself when less than 12 GB are free, and
                                                     builds nothing below 8
  python tools/check.py serve                        the queue itself; target/checks/keep.cmd runs it, and
                                                     again when it ends. Write 0 into target/checks/beat
                                                     to load a changed check.py

The answer ends with 0 when all is well, 1 when something failed, 3 when the
queue is not running.
"""

import ctypes
import hashlib
import json
import msvcrt
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import traceback
from concurrent.futures import ThreadPoolExecutor, wait
from pathlib import Path

ROOT = Path(os.environ.get("NEXIS_CHECK_ROOT") or Path(__file__).resolve().parent.parent)
TREE = Path(os.environ.get("NEXIS_CHECK_TREE") or Path(os.environ["LOCALAPPDATA"]) / "nexis-build" / "tree")
HOME = ROOT / "target" / "checks"
QUEUE, TAKEN, DONE, OUT, APP = (HOME / name for name in ("queue", "taken", "done", "out", "app"))
NOTED = HOME / "noted"  # Questions whose answer nobody has read yet.
NOTED.mkdir(parents=True, exist_ok=True)
BEAT, STATUS, LOG = HOME / "beat", HOME / "status.json", HOME / "log.txt"
BUSY, FULL = HOME / "busy", HOME / "full.json"
BASE, GREEN, HELD = HOME / "newest.json", HOME / "green.json", HOME / "held.json"
USED = HOME / "used.json"
HOLD = HOME / "hold"
# What the present files do not compile with, for all to read; and messages for the build agent to pass on.
ERRORS, STANDING, TELL = HOME / "errors.txt", HOME / "errors.json", HOME / "tell"
FAILING, CHECKED = HOME / "failing.json", HOME / "checked.json"
LOOK_EVERY, TEST_EVERY, TEST_IDLE = 120, 4500, 900
GOOD, BAD, SETS = HOME / "good.json", HOME / "bad.json", HOME / "sets.json"
# Its libraries' features cover those of every other crate.
WIDEST = "ed-app"
JOBS = "4"
STARTS, BEST = HOME / "starts.json", HOME / "start-best.exe"
SPARE = 2e9  # Free memory for a compile nobody asked for.
NO_FULL = HOME / "no-full-test"  # With this file the queue starts no full test by itself: GitHub does it.
PLENTY = 3e9  # Free memory for two compilers at once, or tests beside one.
TESTS_AT_ONCE = 4
TEST_LIMIT, MEASURE_LIMIT = 180, 900
# Presses every button of the app. Takes long and wants the PC for itself, so only by name or in a "stop".
WALK = "walk::"
DEBUG = ROOT / "target" / "debug"
BELOW_NORMAL = getattr(subprocess, "BELOW_NORMAL_PRIORITY_CLASS", 0)


def cargo_path():
    return shutil.which("cargo") or str(Path.home() / ".cargo" / "bin" / "cargo.exe")


def write(path, text):
    """Whole or not at all, as others wait for the file."""
    part = path.with_suffix(".part")
    part.write_text(text, encoding="utf-8")
    os.replace(part, path)


def read_or(path, otherwise=""):
    try:
        return path.read_text(encoding="utf-8")
    except OSError:
        return otherwise


def clip(text, limit):
    return text if len(text) <= limit else text[:limit] + f"\n  ... {len(text) - limit} more characters"


# --- asking -----------------------------------------------------------------


def alive():
    try:
        return time.time() - BEAT.stat().st_mtime < 90
    except OSError:
        return False


def walks(name):
    """Whether somebody asks for the test that presses every button, by this part of its name."""
    return "walk" in name or "every_button" in name


def ask(kind, crates, only=(), args=(), **more):
    """Puts a question in the queue and gives its id."""
    QUEUE.mkdir(parents=True, exist_ok=True)
    env = {k: v for k, v in os.environ.items() if k.startswith(("ED_", "NX_", "NEXIS"))}
    more["who"] = os.environ.get("T3CODE_THREAD_ID", "")
    ident = f"{time.time_ns()}-{os.getpid()}"
    question = dict(id=ident, kind=kind, crates=list(crates), only=list(only), args=list(args), env=env, **more)
    write(QUEUE / f"{ident}.json", json.dumps(question))
    return ident


def wait_for(ident):
    path, seen = DONE / f"{ident}.json", time.time()
    while True:
        if path.exists():
            answer = json.loads(path.read_text(encoding="utf-8"))
            path.unlink(missing_ok=True)
            return answer
        if alive() or at_work():
            seen = time.time()
        elif time.time() - seen > 120:  # Longer than a restart takes.
            (QUEUE / f"{ident}.json").unlink(missing_ok=True)
            text = "The build queue is not running and did not come back in two minutes. Ask again later."
            return dict(code=3, text=text, data={})
        time.sleep(0.3)


def answer_of(ident):
    """The answer when it comes within a minute. After that one process waits for all questions of an agent: each
    waiting process holds memory a compiler needs."""
    me = os.environ.get("T3CODE_THREAD_ID", "")
    path, until = DONE / f"{ident}.json", time.time() + 50
    while me and not path.exists() and time.time() < until:
        time.sleep(0.5)
    if path.exists() or not me:
        answer = wait_for(ident)
        print(answer["text"].rstrip() + "\n")
        return answer["code"]
    write(NOTED / f"{ident}.json", json.dumps(dict(who=me, words=" ".join(sys.argv[1:]))))
    return wait_for_mine(me, ident)


def noted(me):
    """Questions of this agent whose answer it has not read: id -> its words."""
    known = {f.stem: load(f, {}) for f in sorted(NOTED.glob("*.json"))}
    return {i: q["words"] for i, q in known.items() if q.get("who") == me}


def wait_for_mine(me, ident=""):
    """Waits until any question of this agent is answered and prints what is there."""
    lock = NOTED / (hashlib.sha1(me.encode()).hexdigest()[:12] + ".lock")
    holder = lock.open("a+b")
    try:
        holder.seek(0)
        msvcrt.locking(holder.fileno(), msvcrt.LK_NBLCK, 1)
    except OSError:
        print(
            "Noted. Do not ask again and do not wait here: another process of yours waits already "
            "(check.py, in the background) and prints this answer too as soon as it is there."
        )
        return 4
    seen = time.time()
    while mine := noted(me):
        ready = [i for i in mine if (DONE / f"{i}.json").exists()]
        if ready:
            code = 0
            for i in ready:
                answer = wait_for(i)
                (NOTED / f"{i}.json").unlink(missing_ok=True)
                print(f"== {mine.pop(i)}\n{answer['text'].rstrip()}\n")
                code = max(code, answer["code"])
            if mine:
                print("Still waiting: " + "; ".join(mine.values()))
                print("Run `python tools/check.py wait` in the background: it ends with the next answer.")
            return 4 if ident in mine else code
        if alive() or at_work():
            seen = time.time()
        elif time.time() - seen > 120:
            for i in mine:
                (QUEUE / f"{i}.json").unlink(missing_ok=True)
                (NOTED / f"{i}.json").unlink(missing_ok=True)
            print("The build queue is not running and did not come back in two minutes. Ask again later.")
            return 3
        time.sleep(1)
    print("No question of yours waits.")
    return 0


def client(argv):
    if not argv or argv[0] in ("-h", "--help", "help"):
        print(__doc__)
        return 0
    kind, rest = argv[0], argv[1:]
    args = []
    if "--" in rest:
        at = rest.index("--")
        rest, args = rest[:at], rest[at + 1 :]
    if kind == "serve":
        return keep()
    if kind == "work":
        return serve()
    if kind == "status":
        return show_status()
    only, mine = [], ""
    if "--mine" in rest:
        at = rest.index("--mine")
        mine = rest[at + 1]
        del rest[at : at + 2]
        if mine not in OWNERS:
            print(f"--mine takes one of {', '.join(OWNERS)}")
            return 2
    if "--only" in rest:
        at = rest.index("--only")
        only = [n for n in rest[at + 1].split(",") if n]
        del rest[at : at + 2]
    names = [n if n.startswith("ed-") or n == "all" else f"ed-{n}" for n in rest]
    if kind == "all":
        return full()
    if kind == "watch":
        return watch()
    if kind == "stop":
        return integration_stop()
    if kind == "wait":
        return wait_for_mine(os.environ.get("T3CODE_THREAD_ID", ""))
    if kind == "starts":
        return unseen("starts-here", *rest[:2])
    if kind == "starts-here":
        return starts(*rest[:2])
    if kind == "app":
        waiting = [ask("app", names, mine=mine)]
    elif kind == "present":
        waiting = [ask("present", [], **(dict(tree=rest[0]) if rest else {}))]
    elif kind == "clean" and rest in ([], ["--remove"]):
        waiting = [ask("clean", [], args=rest)]
    elif kind == "example" and len(rest) == 2:
        waiting = [ask("example", names[:1], rest[1:], mine=mine)]
    elif kind in ("test", "build", "clippy") and names:
        measure = kind == "test" and any("ignored" in a or a == "--nocapture" or walks(a) for a in args)
        waiting = [ask("measure" if measure else kind, names, only, args, mine=mine)]
    else:
        print(__doc__)
        return 2
    if kind == "app" and (mine or os.environ.get("T3CODE_THREAD_ID", "")).endswith(("ai", OWNERS["ai"][0])):
        answer = wait_for(waiting[0])  # Works on the start of the app, so gets its time too.
        print(answer["text"].rstrip(), flush=True)
        time_starts(answer["text"])
        return answer["code"]
    if kind == "present":
        answer = wait_for(waiting[0])
        print(answer["text"].rstrip() + "\n")
        return answer["code"]
    return max(answer_of(ident) for ident in waiting)


def time_starts(text, tree=""):
    """Of the program an answer names. Remembered only with a tree."""
    if copy := re.search(r"start this copy: (.+)", text):
        unseen("starts-here", copy[1].strip(), *([tree] if tree else []))


def unseen(*words):
    """Runs this file with these words on the desktop of tools/window.py, so that no window comes up before the user."""
    import window

    out = HOME / f"unseen-{os.getpid()}.txt"
    line = subprocess.list2cmdline([sys.executable, "-B", __file__, *words])
    line = ctypes.create_unicode_buffer(f'cmd.exe /s /c "{line} > "{out}" 2>&1"')
    handle, startup = window.desktop(), window.Startup(cb=ctypes.sizeof(window.Startup), desktop=window.DESKTOP)
    process, no_window = window.Process(), 0x08000000
    if not window.kernel32.CreateProcessW(
        None, line, None, None, False, no_window, None, str(ROOT), ctypes.byref(startup), ctypes.byref(process)
    ):
        print(f"start: not measured, error {ctypes.get_last_error()}")
        return 1
    done = window.kernel32.WaitForSingleObject(window.w.HANDLE(process.process), 120_000) == 0
    if not done:
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(process.pid)], capture_output=True)
    print(out.read_text(encoding="utf-8", errors="replace").rstrip() + ("" if done else "\nstopped after 120 s"))
    out.unlink(missing_ok=True)
    del handle
    return 0 if done else 1


def own_index(name):
    """Each process has its own, so that one that was killed leaves no lock in the way of the next."""
    path = HOME / f"{name}-{os.getpid()}.index"
    if not path.exists():
        # What another one knows of the files saves reading them all again.
        for other in sorted(HOME.glob(f"{name}-*.index"), key=lambda f: f.stat().st_mtime, reverse=True):
            try:
                shutil.copyfile(other, path)
                break
            except OSError:
                pass
    return path


def git(*words, index="index", given=None):
    """With an index of its own, so that the real one stays as it is."""
    env = os.environ | {"GIT_INDEX_FILE": str(own_index(index))}
    # As bytes: Python would write line ends git does not want.
    given = None if given is None else given.encode()
    for _ in range(20):
        got = subprocess.run(["git", *words], cwd=ROOT, env=env, input=given, capture_output=True)
        if not got.returncode or b".lock" not in got.stderr:
            break
        time.sleep(1)
    if got.returncode:
        raise RuntimeError(got.stderr.decode(errors="replace"))
    return got.stdout.decode(errors="replace").strip("\n")


SNAPPED = {}  # When each tree was what the files were.


def snapshot(index="index"):
    """The files as they are now, as a git tree. Nothing is committed."""
    for left in (3, 2, 1, 0):
        began = time.time()
        try:
            if not own_index(index).exists():
                git("read-tree", "HEAD", index=index)
            git("add", "-A", index=index)
            git("rm", "-r", "-f", "-q", "--cached", "--ignore-unmatch", "tools/__pycache__", index=index)
            tree = git("write-tree", index=index)
            SNAPPED[tree] = began
            return tree
        except RuntimeError:  # Somebody is writing a file.
            if not left:
                raise
            time.sleep(0.5)


def full():
    """Checks the newest versions that compile together. A crate that fails goes back to its last good version."""
    now = wait_for(ask("settle", []))
    results, todo, notes = {}, ["all"], []
    while not now["code"]:
        tree = now["data"]["tree"]
        notes += now["data"]["notes"]
        answers = [wait_for(i) for i in [ask(k, todo, tree=tree) for k in ("test", "doc", "clippy")]]
        again = sorted({p.split(":")[0] for p in answers[0]["data"].get("failed", ())})
        if again:  # A test that only failed because the machine was busy passes now.
            second = wait_for(ask("test", again, tree=tree))
            answers[0]["data"]["counts"] |= second["data"].get("counts", {})
            answers[0] |= dict(code=second["code"], text=second["text"])
            answers[0]["data"]["failed"] = second["data"].get("failed", ())
        failed = set()
        for a in answers:
            results |= a["data"].get("counts", {})
            failed |= set(a["data"].get("failed", ()))
            if a["code"]:
                print(a["text"].rstrip() + "\n")
        if not any(a["code"] for a in answers):
            passed, ignored = (sum(c[i] for c in results.values()) for i in (0, 2))
            print(f"All green: {passed} tests, {ignored} ignored. Files tested: tree {tree}")
            print("\n".join(notes))
            changed = git("diff-tree", "-r", "--name-only", tree, snapshot("index-watch")).splitlines()
            print("Not in this tree, or changed since:", " ".join(changed) or "nothing")
            keep_versions(GREEN, tree)
            write(FULL, json.dumps(dict(tree=tree, code=0, at=time.strftime("%d. %H:%M"))))
            return 0
        if any(a["code"] == 3 for a in answers) or not failed:
            break
        now = wait_for(ask("settle", [], tree=tree, drop=sorted(failed)))
        todo = now["data"].get("moved", [])
    print(f"Not green.\n{now['text'] if now['code'] else ''}")
    print("\n".join(notes))
    write(FULL, json.dumps(dict(tree="", code=1, at=time.strftime("%d. %H:%M"))))
    return 1


def integration_stop():
    """One tree for everything: the present files, or the newest that compile."""
    looked = wait_for(ask("present", [], stop=True))
    print(looked["text"], flush=True)
    tree = looked["data"].get("tree")
    if looked["code"]:
        base = load(BASE, {})
        tree = base["tree"]
        print(f"so it goes on with the last files that compiled, of {base['when']}", flush=True)
    write(CHECKED, json.dumps(dict(tree=tree)))  # The queue need not do it once more by itself.
    asked = [
        ask("app", [], tree=tree, stop=True),
        ask("test", ["all"], tree=tree, stop=True),
        ask("measure", ["ed-app"], args=[WALK], tree=tree, stop=True),
        ask("doc", ["all"], tree=tree, stop=True),
        ask("clippy", ["all"], tree=tree, stop=True),
    ]
    code, built = 0, ""
    for name, ident in zip(("app", "test", "walk", "doc", "clippy"), asked):
        answer = wait_for(ident)
        write(HOME / f"stop-{name}.txt", answer["text"])
        code |= answer["code"]
        lines = answer["text"].splitlines()
        shown = [l for l in lines if re.search(r"^  FAILED|start this copy|^doc tests|STOPPED after|ended with code|^IN ALL|buttons: ", l)]
        if name == "clippy":
            shown = [f"{sum(l.startswith(w) for l in lines)} {w}s" for w in ("error", "warning")]
        print("\n".join([lines[0], *(f"  {l.strip()}" for l in shown[:60])]), flush=True)
        if name == "app":
            built = answer["text"]
    time_starts(built, tree)
    print(f"tree {tree}; all of it in target/checks/stop-*.txt")
    return code


def starts(program, tree=""):
    """How long the app takes to start, beside the best build so far at the same time: the PC is not always as busy."""
    both = [program, *([str(BEST)] if BEST.exists() else [])]
    runs = {p: [] for p in both}
    with tempfile.TemporaryDirectory(prefix="nexis-starts-", ignore_cleanup_errors=True) as folder:
        for which in both * 3:
            if steps := one_start(which, f"{folder}/{both.index(which)}"):
                runs[which].append(steps)
    if any(len(r) < 3 for r in runs.values()):
        print(f"start: only {[len(r) for r in runs.values()]} of 3 starts showed a window")
        return 1
    now, best = ([{n: sorted(r.get(n, 0.0) for r in runs[p])[1] for n in runs[p][0]} for p in both] * 2)[:2]
    known = load(STARTS, [])
    line = f"start: first frame after {now['all']:.0f} ms (middle of 3), the best build so far beside it {best['all']:.0f} ms"
    if known:
        line += f"; last stop {known[-1]['steps']['all']:.0f} ms"
    if now["all"] > 1.25 * best["all"]:
        slower = {n: (best.get(n, 0.0), t) for n, t in now.items() if n != "all"}
        slower = sorted(slower.items(), key=lambda s: s[1][0] - s[1][1])
        line += "\nSLOWER START: " + ", ".join(f"{n} {a:.0f} -> {b:.0f} ms" for n, (a, b) in slower if b - a > 20)
    print(line)
    if tree:
        write(STARTS, json.dumps([*known, dict(when=time.strftime("%d. %H:%M"), tree=tree, steps=now, best=best)]))
    return 0


def one_start(program, folder):
    """The time of each step up to the first drawn window."""
    words = [program, str(HOME / "start.docx"), f"--data-dir={folder}", "--startup-times"]
    env = os.environ | {"NEXIS_CLIPBOARD": "own"}
    p = subprocess.Popen(words, stderr=subprocess.PIPE, encoding="utf-8", errors="replace", env=env)
    late = threading.Timer(15, kill, (p,))
    late.start()
    steps, before = {}, 0.0
    for line in p.stderr:
        if step := re.match(r"\s*([\d.]+) ms  (.+)", line):
            steps[step[2].strip()], before = float(step[1]) - before, float(step[1])
            if "first frame" in line:
                steps["all"] = before
                break
    late.cancel()
    kill(p)
    p.wait()
    return steps if "all" in steps else None


def watch():
    """Fifteen minutes after the last check, or five when it is quiet."""
    began, last = time.time(), ""
    if FULL.exists():
        last = json.loads(FULL.read_text(encoding="utf-8"))["tree"]
    while alive():
        time.sleep(15)
        quiet = 0 if any(QUEUE.glob("*.json")) else time.time() - LOG.stat().st_mtime
        passed = time.time() - began
        if (passed > 900 or passed > 300 and quiet > 120) and snapshot("index-watch") != last:
            return full()
    print("The build queue is not running.")
    return 3


def show_status():
    try:
        status = json.loads(STATUS.read_text(encoding="utf-8"))
    except OSError:
        print("Nothing has been tested yet.")
        return 0
    for crate, s in sorted(status.items()):
        what = s["broken"] or f"{s['passed']} passed, {s['failed']} failed, {s['ignored']} ignored"
        print(f"{crate:14} {s['at']}  {what}")
        for name in s["failing"]:
            print(f"{'':14}   FAILED {name}")
    if not alive():
        print("The build queue is not running.")
    return 0


# --- the queue --------------------------------------------------------------


def cargo_env():
    more = {"CARGO_TERM_COLOR": "never", "CARGO_TARGET_DIR": str(ROOT / "target")}
    return os.environ | more | load(HOME / "cargo_env.json", {})


class Crates:
    """What the workspace holds, read again for every build."""

    def __init__(self):
        cmd = [cargo_path(), "metadata", "--no-deps", "--offline", "--format-version", "1"]
        got = subprocess.run(cmd, cwd=TREE, env=cargo_env(), capture_output=True, encoding="utf-8", errors="replace")
        if got.returncode:
            raise RuntimeError("cargo cannot read the workspace:\n" + clip(got.stderr, 3000))
        self.packages = {p["name"]: p for p in json.loads(got.stdout)["packages"]}
        self.by_manifest = {os.path.normcase(p["manifest_path"]): n for n, p in self.packages.items()}

    def named(self, names):
        unknown = [n for n in names if n != "all" and n not in self.packages]
        if unknown:
            raise RuntimeError(f"there is no crate {', '.join(unknown)}")
        return sorted(self.packages) if "all" in names else list(dict.fromkeys(names))

    def tests(self, crate):
        """The test programs of a crate: (crate, kind, name)."""
        units = []
        for t in self.packages[crate]["targets"]:
            kind = t["kind"][0]
            if t["test"] and kind in ("lib", "bin", "test"):
                units.append((crate, kind, t["name"]))
        return units

    def needs(self, crate):
        """The crates of this workspace that the tests of `crate` are built from."""
        seen, todo = set(), [(crate, True)]
        while todo:
            name, dev = todo.pop()
            for d in self.packages[name]["dependencies"]:
                if d["name"] in self.packages and (dev or d["kind"] != "dev") and d["name"] not in seen:
                    seen.add(d["name"])
                    todo.append((d["name"], False))
        return seen


def asker_gone(asked):
    """Whether the process that asked has ended, or its id belongs to a younger one."""
    if asked.get("auto") or (NOTED / f"{asked['id']}.json").exists():
        return False
    at, pid = asked["id"].split("-")
    k = ctypes.windll.kernel32
    k.OpenProcess.restype = ctypes.c_void_p
    handle = k.OpenProcess(0x1000, False, int(pid))
    if not handle:
        return k.GetLastError() == 87  # There is no such process.
    try:
        times = [ctypes.c_uint64() for _ in range(4)]
        k.GetProcessTimes(ctypes.c_void_p(handle), *map(ctypes.byref, times))
        began, ended = (t.value for t in times[:2])
        return ended != 0 or began / 1e7 - 11644473600 > int(at) / 1e9
    finally:
        k.CloseHandle(ctypes.c_void_p(handle))


def kill(p):
    subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True)


class Memory(ctypes.Structure):
    _fields_ = [("size", ctypes.c_ulong), ("load", ctypes.c_ulong)] + [(f"n{i}", ctypes.c_ulonglong) for i in range(7)]


def free_memory():
    now = Memory()
    now.size = ctypes.sizeof(now)
    ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(now))
    return now.n1


def jobs():
    """One at a time when memory is short: a rustc of ours takes up to 2 GB, and what does not fit goes to a slow disk."""
    room = free_memory()
    most = int(load(HOME / "cargo_env.json", {}).get("NEXIS_JOBS", JOBS))
    return str(most if room > 1.5 * PLENTY else min(most, 2) if room > PLENTY else 1)


class Build:
    """One run of cargo and what it reported."""

    def __init__(self, crates, on_program=None):
        self.crates, self.on_program = crates, on_program
        self.errors, self.warnings = {}, {}
        self.libs, self.programs = set(), {}
        self.files = set()
        # By crate: the parts its errors are in, and the parts and crates they speak of. By text: the part.
        self.places, self.others, self.part_of_text = {}, {}, {}
        self.stop, self.stopped = None, False
        self.success, self.stderr = False, ""

    def run(self, *cmd, after=()):
        if free_memory() < PLENTY:
            tests_done()
        full, began = [cargo_path(), *cmd, "-j", jobs(), "--offline", "--message-format", "json", *after], time.time()
        p = subprocess.Popen(
            full,
            cwd=TREE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            encoding="utf-8",
            errors="replace",
            env=cargo_env(),
            creationflags=BELOW_NORMAL,
        )
        lines = []

        def read():
            for line in p.stderr:
                SIGN[0] = time.time()
                lines.append(line)
                # Crates of this workspace come with their path, those from outside without.
                foreign = re.match(r"\s*(?:Compiling|Checking) (\S+) v[^(]*$", line)
                if foreign and foreign[1] == "gpui":
                    kill(p)
                    lines.append(f"error: stopped, as cargo began to compile {foreign[1]} again; tell the build agent\n")
                    print(lines[-1], flush=True)

        reader = threading.Thread(target=read, daemon=True)
        reader.start()
        if self.stop:
            threading.Thread(target=self.watch_over, args=(p,), daemon=True).start()
        for line in p.stdout:
            SIGN[0] = time.time()
            try:
                self.take(json.loads(line))
            except ValueError:
                pass
        self.success = p.wait() == 0
        with open(HOME / "builds.txt", "a", encoding="utf-8") as f:
            words = " ".join(w for w in cmd if w not in ("-p", "--keep-going", "--no-fail-fast"))
            f.write(f"{time.strftime('%H:%M:%S')} {time.time() - began:4.0f} s {'ok    ' if self.success else 'FAILED'} {words[:100]}\n")
        self.remember_use()
        reader.join()
        self.stderr = "".join(l for l in lines if not re.match(r"\s*(Compiling|Checking|Finished|Fresh)\b", l))
        texts = "\n".join(t for list_ in self.errors.values() for t in list_)
        locked = re.search(r"LNK1104: cannot open file '([^']+\.exe)'", texts.replace("\\\\", "\\"))
        if locked and not getattr(self, "again", False):
            # Somebody runs this program: move it out of the way.
            self.again = True
            try:
                os.replace(locked[1], f"{locked[1]}.{time.time_ns()}.running")
            except OSError:
                return self
            self.errors.clear()
            return self.run(*cmd, after=after)
        return self

    def remember_use(self):
        used, debug = load(USED, {}), os.path.normcase(DEBUG / "build") + os.sep
        for file in self.files:
            if os.path.normcase(file).startswith(debug):
                used["/".join(Path(file[len(debug) :]).parts[:2])] = int(time.time())
        write(USED, json.dumps(used))

    def watch_over(self, p):
        while p.poll() is None:
            if self.stop():
                self.stopped = True
                kill(p)
                return
            time.sleep(0.5)

    def take(self, m):
        self.files.update(m.get("filenames", ()))
        if m.get("out_dir"):
            self.files.add(m["out_dir"])
        crate = self.crates.by_manifest.get(os.path.normcase(m.get("manifest_path", "")))
        if crate is None:
            return
        unit = (crate, m["target"]["kind"][0], m["target"]["name"])
        if m["reason"] == "compiler-message":
            level, text = m["message"]["level"], m["message"]["rendered"] or m["message"]["message"]
            kept = {"error": self.errors, "warning": self.warnings}.get(level.split(":")[0])
            if kept is not None and not re.match(r"(warning|error): (\d+ warnings?|aborting|could not)", text):
                known = kept.setdefault(unit, [])
                if text not in known:
                    known.append(text)
                    self.place(crate, m["message"], text, level.startswith("error"))
        elif m["reason"] == "compiler-artifact":
            if m["profile"]["test"]:
                if m["executable"] and self.on_program:
                    self.on_program(unit, m["executable"])
            elif m["executable"]:
                self.programs[unit] = m["executable"]
            if unit[1] in ("lib", "bin") and not m["profile"]["test"]:
                self.libs.add(crate)

    def broken_libs(self):
        """Crates that nothing can be built on now."""
        return {c for c, kind, _ in self.errors if kind in ("lib", "custom-build") and c not in self.libs}

    def culprits(self, unit):
        """The crates because of which this unit was not built."""
        crate = unit[0]
        within = {crate} | self.crates.needs(crate)
        if broken := within & self.broken_libs():
            return broken
        if unit in self.errors or unit[1] == "clippy" and any(e[0] == crate for e in self.errors):
            return {crate}
        if not self.errors and ("custom build command" in self.stderr or "exit successfully" not in self.stderr):
            return within & {f"ed-{d}" for d in re.findall(r"crates[\\/]([\w-]+)", self.stderr)}
        return set()

    def place(self, crate, message, text, error):
        main, other, todo = set(), set(), [message]
        while todo:
            note = todo.pop()
            todo += note["children"]
            for span in note["spans"]:
                if part := part_of(span["file_name"].replace("\\", "/")):
                    (main if note is message and span["is_primary"] else other).add(part)
        self.part_of_text[text] = main
        if error:
            names = {n.replace("_", "-") for n in re.findall(r"\bed_\w+", text)} - {crate}
            self.places.setdefault(crate, set()).update(main)
            self.others.setdefault(crate, set()).update(other - main, names)

    def fault(self, crate):
        """What an error in this crate says: the first one in a line, where they are and what they speak of."""
        return self.why(crate), sorted(self.places.get(crate, ())), sorted(self.others.get(crate, ()))

    def why(self, crate):
        """The first error in this crate, in one line."""
        for text in messages(self.errors, {crate}, 1) or [self.stderr.strip()]:
            at = re.search(r"--> (\S+)", text)
            return text.splitlines()[0][:200] + (f" ({at[1]})" if at else "") if text else "cargo failed"


def messages(found, crates, most):
    """The texts for these crates, each once."""
    texts = [t for (c, _, _), list_ in found.items() if c in crates for t in list_]
    texts = list(dict.fromkeys(texts))
    shown = [clip(t.rstrip(), 1500) for t in texts[:most]]
    if len(texts) > most:
        shown.append(f"... and {len(texts) - most} more")
    return shown


def named(asked):
    """The parts of test names somebody asks for."""
    if asked["kind"] != "test":
        return []
    return [a for a in asked["args"] if not a.startswith("-")]


def may_have(unit, names):
    """Whether this test program may have a test with such a name, by a look at its files."""
    crate, kind, program = unit
    folder = TREE / "crates" / crate[3:]
    if kind == "test":
        files = [folder / "tests" / f"{program}.rs", *(folder / "tests" / program).rglob("*.rs")]
    else:
        files = [*(folder / "src").rglob("*.rs")]
    # The last piece of a name is a function or a module.
    pieces = [[w for w in n.split("::") if w][-1:] or [n] for n in names]
    words = [re.escape(w[0]) for w in pieces]
    wanted = re.compile(rf"\b(?:fn|mod) \w*(?:{'|'.join(words)})")
    for file in files:
        if any(w[0] in file.stem for w in pieces) or wanted.search(read_or(file)):
            return True
    return False


class Question:
    def __init__(self, asked, units=()):
        self.asked, self.notes, self.data = asked, {}, {}
        # Not answered yet, and of these the ones not built yet.
        self.units = self.left = self.todo = None
        # The parts that must be as they are now; any other may be older. Unsure: a guess that may be given up.
        self.own, self.unsure = own_parts(asked)
        self.parts, self.failed, self.counts = {}, False, {}
        self.began = time.time()

    def set_units(self, crates):
        asked, kind = self.asked, self.asked["kind"]
        if kind == "app":
            units = [(WIDEST, "bin", "nexis")]
        elif kind == "example":
            units = [(crates.named(asked["crates"])[0], "example", asked["only"][0])]
        elif kind == "clippy":
            units = [(c, "clippy", "") for c in crates.named(asked["crates"])]
        else:
            units = [u for c in crates.named(asked["crates"]) for u in crates.tests(c)]
            if asked["only"]:
                units = [u for u in units if u[2] in asked["only"] or u[1] in asked["only"]]
            elif named(asked):
                units = [u for u in units if may_have(u, named(asked))] or units
        if not units:
            raise RuntimeError("there are no such test programs")
        self.units, self.left, self.todo = units, set(units), set(units)

    def result(self, unit, text, failed, counts=None, where=()):
        """Takes what came out for one test program; the last one answers."""
        with ANSWERING:
            if unit not in self.left:
                return
            self.left.discard(unit)
            self.todo.discard(unit)
            self.parts[unit] = text
            self.failed |= failed
            self.counts[unit] = counts
            if failed:
                names = counts[3] if counts and len(counts) > 3 else []
                parts = where or {part_of_test(unit, n) for n in names} or {unit[0]}
                self.data["failed"] = sorted({*parts, *self.data.get("failed", ())})
            if self.left:
                return
        self.finish()

    def finish(self, extra=()):
        texts = list(dict.fromkeys(self.parts[u] for u in self.units if self.parts.get(u)))
        if self.asked["kind"] == "test":
            self.data["counts"] = {
                c: [sum(n[i] for u, n in self.counts.items() if n and u[0] == c) for i in (0, 1, 2)]
                for c in {u[0] for u in self.units}
            }
        if self.asked["kind"] == "clippy" and not texts:
            texts = ["clean"]
        if len(known := [c for c in self.counts.values() if c]) > 1:
            passed, failed, ignored = (sum(c[i] for c in known) for i in range(3))
            stopped = sum(": STOPPED after" in t.partition("\n")[0] for t in self.parts.values() if t)
            extra = [*extra, f"IN ALL: {passed} passed, {failed} failed, {stopped} stopped (result unknown), {ignored} ignored"]
        self.answer("\n".join([*texts, *extra]), self.failed)
        if self.asked["kind"] == "test" and not self.asked["only"] and not self.asked["args"]:
            remember(self)

    def answer(self, text, failed):
        asked = self.asked
        waited = self.began - int(asked["id"].split("-")[0]) / 1e9
        took = time.time() - self.began
        names = " ".join(asked["crates"] + asked["only"])
        verdict = "FAILED" if failed else "ok"
        head = f"{asked['kind']} {names}: {verdict} (waited {waited:.0f} s, took {took:.0f} s)"
        text = "\n".join([head, *self.notes.values(), text]).replace(str(TREE), str(ROOT))
        if asked.get("auto") or asked.get("stop") and asked["kind"] == "test":
            tested(text)
        if not asked.get("auto"):
            write(DONE / f"{asked['id']}.json", json.dumps(dict(code=int(failed), text=text, data=self.data)))
        with (HOME / "answers.txt").open("a", encoding="utf-8") as kept:
            kept.write(f"=== {time.strftime('%H:%M:%S')} {clip(text, 1500)}\n")
        with LOG.open("a", encoding="utf-8") as log:
            log.write(f"{time.strftime('%H:%M:%S')} {head}\n")
        (TAKEN / f"{asked['id']}.json").unlink(missing_ok=True)


ANSWERING = threading.RLock()


def remember(question):
    with ANSWERING:
        try:
            status = json.loads(STATUS.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            status = {}
        for crate in dict.fromkeys(u[0] for u in question.units):
            units = [u for u in question.units if u[0] == crate]
            counts = [question.counts.get(u) for u in units]
            known = [c for c in counts if c]
            status[crate] = dict(
                at=time.strftime("%d. %H:%M"),
                broken="" if all(counts) else "does not build",
                passed=sum(c[0] for c in known),
                failed=sum(c[1] for c in known),
                ignored=sum(c[2] for c in known),
                failing=[n for c in known for n in c[3]],
            )
        write(STATUS, json.dumps(status, indent=1))


RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored; .*?finished in ([\d.]+)s", re.M)


AT_WORK, ENTRY = [0], threading.Lock()


def run_program(*what):
    """Runs a test program; with little memory left it waits until the others are done."""
    with ENTRY:
        while AT_WORK[0] and free_memory() < 0.7e9:
            SIGN[0] = time.time()
            time.sleep(1)
        AT_WORK[0] += 1
    try:
        return run_now(*what)
    finally:
        AT_WORK[0] -= 1


def run_now(crates, unit, exe, args, env, limit):
    """Runs a test program as cargo does. Gives (text, failed, counts)."""
    crate, kind, name = unit
    folder = Path(crates.packages[crate]["manifest_path"]).parent
    env = cargo_env() | env | {"CARGO_MANIFEST_DIR": str(folder), "CARGO_PKG_NAME": crate, "CARGO": cargo_path()}
    title = crate if kind == "lib" else f"{crate} {name}"
    began = time.time()
    p = subprocess.Popen(
        [exe, *args],
        cwd=folder,
        env=env,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        encoding="utf-8",
        errors="replace",
        creationflags=BELOW_NORMAL,
    )
    try:
        out, _ = p.communicate(timeout=limit)
        ended = ""
    except subprocess.TimeoutExpired:
        kill(p)
        out, _ = p.communicate()
        ended = f"STOPPED after {limit} s, result unknown"
    path = OUT / f"{crate}-{name}.txt"
    try:
        path.write_text(out, encoding="utf-8")
    except OSError:
        pass
    SIGN[0] = time.time()
    found = RESULT.search(out)
    if not found:
        ended = ended or f"ended with code {p.returncode & 0xFFFFFFFF:#x} before its tests were done"
        running = clip("\n".join(out.splitlines()[-30:]), 4000)
        failed = int("STOPPED" not in ended)
        return f"{title}: {ended}\n{running}", True, (0, failed, 0, [f"{name} ({ended})"])
    passed, failed, ignored = (int(found[i]) for i in (1, 2, 3))
    text = f"{title}: {passed} passed, {failed} failed, {ignored} ignored ({found[4]} s)"
    failing = []
    if failed:
        first, last = out.find("\nfailures:\n"), out.rfind("\nfailures:\n")
        failing = [l.strip() for l in out[last + 11 :].splitlines() if l.startswith("    ")]
        details = re.split(r"\n(?=---- .* stdout ----\n)", out[first + 11 : last]) if last > first else []
        shown = [clip(d.strip(), 1800) for d in details if d.strip()][:12]
        text += "\n" + "\n".join(["  FAILED " + n for n in failing] + shown) + f"\n  whole output: {path}"
    if "--nocapture" in args or "--show-output" in args:
        text += "\n" + (out if len(out) < 20000 else "...\n" + out[-20000:])
    return text, failed > 0, (passed, failed, ignored, failing)


def select(units):
    """Cargo's words for these test programs and nothing else."""
    words = ["-p", WIDEST]
    for crate in sorted({u[0] for u in units} - {WIDEST}):
        words += ["-p", crate]
    if any(kind == "lib" for _, kind, _ in units):
        words.append("--lib")
    for kind in ("bin", "test"):
        for name in sorted({n for _, k, n in units if k == kind}):
            words += [f"--{kind}", name]
    return words


# --- which version of each crate --------------------------------------------


# First match wins. The parts bear the names of their owners below.
PARTS = {
    "app": [
        ("pdf", r"src/(view|deck|sheet)/(equation|ink)"),
        ("fonts", r"src/(fonts|pdf_view/fonts)"),
        ("refs", r"src/view/(comments|review|refs|spell|compare|protect)"),
        ("docx", r"src/view/(objects|design|picture)"),
        ("word", r"src/view(\.rs|/)"),
        ("view", r"src/(pdf_view/|pdf_export|print|canvas|paint\.rs|raster\.rs|sheet/(pages|page_layout))"),
        ("formula", r"src/sheet/(formulas|data|tables|pivots)"),
        ("sheet", r"src/sheet(\.rs|/)"),
        ("deck", r"src/deck/(insert|review|master|media|outline|form|diagram|fancy|spelling|actions|home|object|select|reuse|compare|thesaurus)"),
        ("slides", r"src/(deck|show)(\.rs|/)"),
        ("ai", ""),
    ],
    "ui": [
        ("pdf", r"src/((shell|actions)/(word|slides|sheet)_(equation|ink)|equations|ink)"),
        ("fonts", r"src/fonts"),
        ("refs", r"src/(shell|actions)/word_(review|refs)"),
        ("docx", r"src/(shell|actions)/word_(insert|design|object)"),
        ("word", r"src/(shell|actions)/word"),
        ("view", r"src/(shell|actions)/(pdf|print|sheet_layout|sheet_page)"),
        ("formula", r"src/(shell|actions)/sheet_(formula|data)"),
        ("sheet", r"src/(shell|actions)/sheet"),
        ("deck", r"src/(shell|actions)/(home_slides|slides_(insert|review|view|sections|home|object|shape|picture|table|diagram))"),
        ("slides", r"src/(shell|actions)/slides"),
        ("ai", r"src/(ai_settings|chat|markdown)"),
        ("shared", ""),
    ],
    "model": [
        ("pdf", r"src/(doc|slides?)(_ops)?/(tests/)?(equation|ink)"),
        ("formula", r"src/sheet(_ops)?/(tests/)?(tables|pivots|outline|scenarios)"),
        ("view", r"src/sheet(_ops)?/(tests/)?(page_setup|pages)"),
        ("sheet", r"src/sheet(_ops)?(\.rs|/)"),
        ("refs", r"src/doc(_ops)?/(tests/)?(refs|review|track|notes|compare|protect|sources)"),
        ("docx", r"src/doc(_ops)?(\.rs|/)"),
        ("deck", r"src/slide(s|_ops)/(tests/)?(comments|sections|masters|media|headers|form|diagram|fancy|spelling|actions|home|select|body|case|reuse|shape_styles|table_look|thesaurus|album)"),
        ("slides", r"src/slide(s|_ops)(\.rs|/)"),
        ("shared", ""),
    ],
    "editor": [
        ("pdf", r"src/rich/(equation|ink)"),
        ("refs", r"src/rich/(review|markup|note|contents|refs|spell|compare|captions|index)"),
        ("docx", r"src/rich/(objects|pictures|shapes)"),
        ("word", ""),
    ],
    "docx": [("pdf", r"src/((read|write|tests)/)?(equation|ink)"), ("refs", r"src/((read|write|tests)/)?(compare|protect|sources|index)"), ("docx", "")],
    "grid": [
        ("pdf", r"src/((read|write|tests)/)?(equation|ink)"),
        ("view", r"(src|tests/it)/(pages|page_layout)"),
        ("formula", r"(src|tests/it)/(pivot|table|trace|watch|outline)"),
        ("sheet", ""),
    ],
    "xlsx": [
        ("pdf", r"src/((read|write|tests)/)?(equation|ink)"),
        ("formula", r"src/(tests/)?(tables|pivots|outline|scenarios)"),
        ("view", r"src/(tests/)?page_setup"),
        ("sheet", ""),
    ],
    "pptx": [("pdf", r"src/((read|write|tests)/)?(equation|ink)"), ("deck", r"src/(comments|sections|masters|media|headers|outline|compare|form|diagram|fancy|spelling|actions)"), ("slides", "")],
    "slides": [("pdf", r"src/((read|write|tests)/)?(equation|ink)"), ("deck", r"src/(comments|sections|masters|media|headers|outline|compare|form|diagram|fancy|spelling|actions|home|select|body|case|reuse|shape_styles|table_look|thesaurus|album)"), ("slides", "")],
}
TAG = hashlib.sha1(json.dumps(PARTS).encode()).hexdigest()[:8]
# The end of the id of each owner's thread, and what is theirs besides the parts of their name.
OWNERS = dict(
    sheet=("3a75190e-946a-4735-a0ef-95eed9821910", ""),
    formula=("c6de58ca-f6c7-4196-8068-c77e907f969d", "ed-formula"),
    slides=("9aa31f49-8c99-4f59-bae6-7a4a249f73f5", "ed-chart ed-play"),
    word=("8558cd53-9f15-40ba-b8b4-830bb0456525", ""),
    docx=("d3e5fafb-32b0-462f-92f8-03d6c8a22607", ""),
    refs=("4d1c7d70-36c1-4549-aeb5-f3ceccb73d49", "ed-ai-tools"),
    pdf=("00693631-8bc3-40da-9567-aa3a94f78529", "ed-pdf ed-pdf-read ed-pdf-word ed-shapes ed-math"),
    view=("2cc84b43-910a-44da-ae4e-5df4972849fc", "ed-render ed-print"),
    deck=("79cf39d3-b9c7-4ef5-a53a-ed11543704ea", ""),
    fonts=("dffed1c3-aec5-4169-9296-90ddd4a9e22f", "ed-text ed-spell"),
    ai=("14eb618f-b190-4beb-b6db-084e91109947", "ed-ai-client ed-store ed-html ed-ui:shared"),
)


def owned(name):
    return {*OWNERS[name][1].split(), *(f"ed-{c}:{g}" for c, groups in PARTS.items() for g, _ in groups if g == name)}


def part_of(path):
    """The part of the workspace this file belongs to, None when it is in no crate."""
    if not (found := re.match(r"crates/([^/]+)/(.+)", path)):
        return None
    crate, rest = found[1], found[2]
    group = next((name for name, rule in PARTS.get(crate, ()) if re.match(rule, rest)), None)
    return f"ed-{crate}:{group}" if group else f"ed-{crate}"


def part_of_test(unit, name):
    crate, kind, program = unit
    inside = "/".join(name.split("::")[:-1]) or "lib"
    return part_of(f"crates/{crate[3:]}/" + (f"tests/{program}.rs" if kind == "test" else f"src/{inside}.rs"))


def parts_of(crate):
    groups = PARTS.get(crate[3:])
    return {f"{crate}:{name}" for name, _ in groups} if groups else {crate}


def crate_of(part):
    return part.split(":")[0]


def own_parts(asked):
    """What the asker works on, and whether that is only a guess."""
    if asked.get("tree") or "all" in asked["crates"]:
        return set(), False
    who = asked.get("mine") or next((n for n, (id_, _) in OWNERS.items() if asked.get("who", "").endswith(id_)), None)
    named = set(asked["crates"])
    whole = {c for c in named if c[3:] not in PARTS}
    if not who:
        # The other crates of the question tell.
        who = next((n for n in OWNERS if whole & owned(n)), None)
    if who:
        return whole | owned(who), False
    return {p for c in named for p in parts_of(c)}, bool(named)


def touched(part, seconds):
    """Whether a file of this part changed in the last seconds."""
    crate = ROOT / "crates" / crate_of(part)[3:]
    for at, _, names in os.walk(crate):
        for name in names:
            path = Path(at) / name
            if part_of(path.relative_to(ROOT).as_posix()) == part and time.time() - path.stat().st_mtime < seconds:
                return True
    return False


def files_of(tree):
    """The files of a git tree, as git's index takes them."""
    return [line for line in git("ls-tree", "-r", "-z", tree).split("\0") if line]


def versions(tree):
    """The parts in a git tree, each with a name for the state of its files."""
    parts = {}
    for line in files_of(tree):
        if part := part_of(line.split("\t", 1)[1]):
            parts.setdefault(part, []).append(line)
    (HOME / "parts").mkdir(exist_ok=True)
    known = {}
    for part, lines in parts.items():
        text = "\0".join(lines)
        known[part] = hashlib.sha1(text.encode()).hexdigest()
        path = HOME / "parts" / known[part]
        if not path.exists():
            write(path, text)
    return known


def compose(root, picks, lock=None):
    """A git tree with the files of `root`, but these versions of the parts."""
    lines = [line for line in files_of(root) if not line.split("\t", 1)[1].startswith("crates/")]
    if lock:
        lines = [f"100644 blob {lock}\tCargo.lock" if line.endswith("\tCargo.lock") else line for line in lines]
    for version in picks.values():
        if version:
            lines += (HOME / "parts" / version).read_text(encoding="utf-8").split("\0")
    git("read-tree", "--empty", index="index-mix")
    git("update-index", "-z", "--index-info", index="index-mix", given="\0".join(lines) + "\0")
    return git("write-tree", index="index-mix")


def load_versions(path):
    kept = load(path, None) or dict(tree=git("rev-parse", "HEAD^{tree}"), when="the last commit")
    if kept.get("tag") != TAG:  # Divided in another way then.
        parts = versions(kept.get("tree") or compose("HEAD", kept["crates"]))
        kept |= dict(tag=TAG, crates=parts, at=dict.fromkeys(parts, kept.get("when", "before")))
    return kept


def load(path, otherwise):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return otherwise


def load_good():
    kept = load(GOOD, {})
    if TAG in kept or not kept:
        return kept.get(TAG, {})
    # Divided in another way since: what is still one part goes on.
    old = {p: [v for v in vs if (HOME / "parts" / v).exists()] for p, vs in next(iter(kept.values())).items()}
    return {p: [v for v in vs if {part_of(f) for f in paths(v)} == {p}] for p, vs in old.items()}


def load_base():
    """The base, and the last versions of each crate that compiled at all, newest first."""
    return load_versions(BASE) | dict(good=load_good())


def first_seen(version):
    try:
        return (HOME / "parts" / version).stat().st_mtime
    except (OSError, TypeError):
        return 0


def compiled(crates, picks):
    """Remembers these versions as good ones."""
    good, new = load_good(), False
    for part, version in picks.items():
        if version and crate_of(part) in crates and version not in good.setdefault(part, []):
            good[part] = sorted([version, *good[part]], key=first_seen, reverse=True)[:5]
            new = True
    if new:
        write(GOOD, json.dumps({TAG: good}, indent=1))
    together({c: {p: v for p, v in picks.items() if v and crate_of(p) == c} for c in crates})


def together(picks):
    """Remembers for each crate the versions of its parts that compiled together, the newest set first."""
    sets, new = load(SETS, {}), False
    for crate, mine in picks.items():
        known = sets.setdefault(crate, [])
        if mine not in known:
            known.insert(0, mine)
            known.sort(key=lambda m: max(map(first_seen, m.values())), reverse=True)
            del known[8:]
            new = True
    if new:
        write(SETS, json.dumps(sets, indent=1))


def set_before(crate, picks):
    """The newest set of this crate that compiled, or the one before when it is that already."""
    now = {p: v for p, v in picks.items() if v and crate_of(p) == crate}
    known = [m for m in load(SETS, {}).get(crate, []) if all((HOME / "parts" / v).exists() for v in m.values())]
    known = [m for m in known if set(m) <= parts_of(crate)]
    if now in known:
        known = known[known.index(now) + 1 :]
    return known[0] if known else None


def next_older(part, version, older):
    """The version to try instead of this one, and since when it is known."""
    last = older["crates"].get(part)
    before = first_seen(version) if version in older.get("good", {}).get(part, []) else time.time()
    for good in older.get("good", {}).get(part, []):
        if first_seen(last) < first_seen(good) < before:
            return good, time.strftime("%H:%M", time.localtime(first_seen(good)))
    return last, older["at"].get(part)


def keep_versions(path, tree):
    """Remembers this set of versions and since when each is known."""
    old, now, crates = load_versions(path), time.strftime("%H:%M"), versions(tree)
    at = {c: old["at"][c] if old["crates"].get(c) == v else now for c, v in crates.items()}
    epoch = SNAPPED.get(tree, 0)
    write(path, json.dumps(dict(tag=TAG, tree=tree, when=now, epoch=epoch, crates=crates, at=at), indent=1))


def files_in(folder):
    """Size and time of the files in the copy, by their names."""
    found = {}
    for at, folders, names in os.walk(folder):
        if Path(at) == TREE and "target" in folders:
            folders.remove("target")
        for name in names:
            path = Path(at) / name
            try:
                info = path.stat()
            except OSError:  # A test has just removed it.
                continue
            found[path.relative_to(TREE).as_posix()] = [info.st_size, info.st_mtime_ns]
    return found


def differences(wanted):
    """The files of the copy that are not as wanted (name: blob), and all files there."""
    held, there = load(HELD, {}), files_in(TREE)
    differ = [n for n, blob in wanted.items() if n not in there or held.get(n) != [blob, *there[n]]]
    return [*differ, *(there.keys() - wanted.keys())], there


def lay_out(tree):
    """Makes the copy hold exactly this git tree. What it writes gets the present time, as cargo goes by that."""
    TREE.mkdir(parents=True, exist_ok=True)
    if not (TREE / "target").exists():  # Some tests write to ../../target.
        subprocess.run(["cmd", "/c", "mklink", "/J", str(TREE / "target"), str(ROOT / "target")], capture_output=True)
    wanted = {}
    for line in files_of(tree):
        what, name = line.split("\t", 1)
        wanted[name] = what.split()[2]
    if any(not n.endswith((".rs", ".toml", ".lock", ".md")) for n in differences(wanted)[0]):
        tests_done()  # They may be reading it.
    bring_back()
    differ, there = differences(wanted)
    todo, gone = [n for n in differ if n in wanted], [n for n in differ if n not in wanted]
    for name in gone:
        (TREE / name).unlink()
    for at, folders, names in os.walk(TREE / "crates", topdown=False):
        if not os.listdir(at):  # Cargo takes an empty folder for a crate.
            os.rmdir(at)
    if todo:
        HELD.unlink(missing_ok=True)
        given = "".join(f"{wanted[n]}\n" for n in todo).encode()
        got = subprocess.run(["git", "cat-file", "--batch"], cwd=ROOT, input=given, capture_output=True, check=True)
        out, pos = got.stdout, 0
        for name in todo:
            end = out.index(b"\n", pos)
            size = int(out[pos:end].split()[2])
            path = TREE / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(out[end + 1 : end + 1 + size])
            pos = end + 2 + size
            info = path.stat()
            there[name] = [info.st_size, info.st_mtime_ns]
    write(HELD, json.dumps({n: [blob, *there[n]] for n, blob in wanted.items()}))


def bring_back():
    """Files that a test or cargo wrote in the copy also go to the checkout, unless they changed there meanwhile."""
    if not (held := load(HELD, None)):
        return
    written = files_in_root() | ({} if RUNNING else files_in(TREE / "crates"))
    for name, now in written.items():
        old = held.get(name)
        if old and old[1:] == now:
            continue
        there = ROOT / name
        if old:
            before = git("cat-file", "blob", old[0]) if there.exists() else None
            if before is None or there.read_text(encoding="utf-8", errors="replace").strip("\n") != before:
                continue
        elif there.exists() or not there.parent.parent.exists():
            continue
        there.parent.mkdir(exist_ok=True)
        shutil.copyfile(TREE / name, there)


def files_in_root():
    """Cargo.lock, when cargo wrote it for the crates as they are in the checkout."""
    for path in (TREE / "crates").glob("*/Cargo.toml"):
        there = ROOT / path.relative_to(TREE)
        if not there.exists() or there.read_text(encoding="utf-8") != path.read_text(encoding="utf-8"):
            return {}
    info = (TREE / "Cargo.lock").stat()
    return {"Cargo.lock": [info.st_size, info.st_mtime_ns]}


NEEDS = {}
# What did not compile: a crate, with the versions of all it is built from.
BROKEN = load(BAD, {})


def closure(crate):
    """The parts from which this crate is built."""
    return {p for c in {crate} | NEEDS.get(crate, set()) for p in parts_of(c)}


def state(mode, crate, picks):
    within = sorted(closure(crate))
    return " ".join([mode, crate, *(str(picks.get(c)) for c in within)])


def paths(version):
    if not version:
        return set()
    return {line.split("\t", 1)[1] for line in (HOME / "parts" / version).read_text(encoding="utf-8").split("\0")}


def named_by(part, picks, older):
    """The parts with a `mod` line for a file that `part` does not have in its older version."""
    found = set()
    for path in paths(picks.get(part)) - paths(next_older(part, picks.get(part), older)[0]):
        folder, name = path.rsplit("/", 1)
        if name == "mod.rs":
            folder, name = folder.rsplit("/", 1)
        for above in (f"{folder}/mod.rs", f"{folder}/lib.rs", f"{folder}/main.rs", f"{folder}.rs"):
            whose = part_of(above)
            try:
                text = (ROOT / above).read_text(encoding="utf-8") if whose != part else ""
            except OSError:
                continue
            if re.search(rf"^\s*(pub(\(\w+\))? )?mod {re.escape(name.removesuffix('.rs'))};", text, re.M):
                found.add(whose)
    return {p for p in found if picks.get(p) and picks[p] != next_older(p, picks[p], older)[0]}


def goes_back(crate, own, picks, older, others=()):
    """Which crate as a whole goes back to a set of parts that compiled: this one, or one its errors speak of."""
    if not older.get("good"):
        return None, None
    needed = {crate_of(p) for p in closure(crate)}
    for c in [crate, *sorted({crate_of(o) for o in others} & needed - {crate})]:
        if not own & parts_of(c) and (before := set_before(c, picks)):
            return c, before
    return None, None


def moves(crate, own, picks, older, places=(), others=()):
    """The parts to replace by an older version as `crate` does not compile; none if the asker must see to it."""
    if whole := goes_back(crate, own, picks, older, others)[0]:
        return parts_of(whole)
    changed = {p for p in closure(crate) if picks.get(p) != older["crates"].get(p)}
    if guilty := changed & (set(places) or parts_of(crate)):
        going = guilty - own
    else:
        going = changed - own
        going = {p for p in going if p in others or crate_of(p) in others} or going
    # A file goes together with the line that names it.
    while going:
        names = {p: named_by(p, picks, older) for p in going}
        stay = {p for p in going if names[p] & own}
        more = set().union(*names.values()) - own - going
        if not stay and not more:
            break
        going = (going | more) - stay
        if stay:
            own = own | stay
    return going


def replace(crate, own, picks, older, notes, fault, what="does not compile"):
    """Does that, and notes why. False when there is nothing to replace."""
    error, places, others = fault
    whole, before = goes_back(crate, own, picks, older, others)
    if whole:
        whose = "its present version" if whole == crate else f"{crate} with its present version"
        when = time.strftime("%H:%M", time.localtime(max(map(first_seen, before.values()))))
        notes[whole] = f"built with {whole} as of {when}, because {whose} {what}: {error}"
        print(time.strftime("%H:%M:%S"), f"{whole} as of {when}: {crate} {what}: {error}", flush=True)
        for p in parts_of(whole) & picks.keys() | before.keys():
            picks[p] = before.get(p)
        return True
    going = moves(crate, own, picks, older, places, others)
    why = f"{what}: {error}" if error else what
    for p in going:
        picks[p], since = next_older(p, picks[p], older)
        since = f"as of {since}" if since else "left out"
        whose = "its present version" if crate == crate_of(p) else f"{crate} with its present version"
        notes[p] = f"built with {p} {since}, because {whose} {why}"
        print(time.strftime("%H:%M:%S"), f"{p} {since}: {crate} {why}", flush=True)
    return bool(going)


def skip_known(modes, own, picks, older, notes):
    """Replaces what is known not to compile."""
    again = True
    while again:
        again = False
        for crate in sorted({crate_of(p) for p in picks}):
            fault = next((BROKEN[k] for m in modes if (k := state(m, crate, picks)) in BROKEN), None)
            if fault and replace(crate, own, picks, older, notes, fault):
                again = True


def prepare(tree, picks):
    lay_out(tree)
    crates = Crates()
    NEEDS.clear()
    NEEDS.update({c: crates.needs(c) for c in crates.packages})
    return crates


def ready(root, own, picks, older, notes):
    """Lays the versions out; a crate whose Cargo.toml cannot be read is replaced too."""
    while True:
        try:
            return prepare(compose(root, picks), picks)
        except RuntimeError as e:
            named = {f"ed-{d}" for d in re.findall(r"crates[\\/]([\w-]+)", str(e))}
            fault = " ".join(str(e).split())[:300], [], []
            # Before there is a base, the last commit; a new crate is left out.
            older = older or load_versions(BASE)
            if not any([replace(c, own, picks, older, notes, fault) for c in named]):
                raise


def learn(mode, crate, picks, build):
    # Not when the linker ran out of memory or found a file in use.
    if "LNK1" not in str(build.errors) and "os error" not in build.stderr:
        BROKEN[state(mode, crate, picks)] = build.fault(crate)
        write(BAD, json.dumps(dict(list(BROKEN.items())[-300:])))


# --- answering --------------------------------------------------------------


def do_units(batch):
    """Tests, builds, clippy and programs."""
    base, by_tree = load(BASE, {}), {}
    at, newer = base.get("epoch", 0), snapshot() != base.get("tree")
    for asked in batch:
        q, tree = Question(asked), asked.get("tree")
        if not tree and newer and int(asked["id"].split("-")[0]) / 1e9 < at:
            # What was there when it was asked has compiled since: one build for all of them.
            tree = base["tree"]
            when = time.strftime("%H:%M:%S", time.localtime(at))
            q.notes["base"] = f"with all files as of {when}, the newest that compile together and newer than the question"
        by_tree.setdefault(tree, []).append(q)
    for tree, questions in by_tree.items():
        work(questions, tree)


def work(pending, fixed):
    root = fixed or snapshot()
    present = versions(root)
    # The base is minutes old, so what does not compile goes straight back to it.
    older = None if fixed or not BASE.exists() else load_base() | dict(good={})
    clippy = pending[0].asked["kind"] == "clippy"
    modes = ("lib", "clippy") if clippy else ("lib",)
    while pending:
        # The question that waits longest decides; the others come along as far as their own crates are in.
        first, picks, notes = pending[0], dict(present), {}
        if older:
            skip_known(modes, first.own, picks, older, notes)
        rounds = 0
        while first in pending:
            rounds += 1
            if older and rounds == 3:  # No long search: all but the asker's parts as in the base.
                for p in picks.keys() | older["crates"].keys():
                    if p not in first.own and picks.get(p) != older["crates"].get(p):
                        picks[p] = older["crates"].get(p)
                        notes[p] = f"built with {p} as of {older['at'].get(p) or 'before it was new'}, to answer sooner"
            try:
                crates = ready(root, first.own, picks, older, notes)
            except RuntimeError as e:
                first.answer(str(e), True)
                pending.remove(first)
                break
            active = []
            for q in list(pending):
                try:
                    if q.units is None:
                        q.set_units(crates)
                except RuntimeError as e:
                    q.answer(str(e), True)
                    pending.remove(q)
                    continue
                within = {p for u in q.todo for p in closure(u[0])}
                if any(picks.get(p) != present.get(p) for p in q.own & within):
                    continue
                q.notes |= {p: n for p, n in notes.items() if p in within}
                active.append(q)
            if first not in pending:
                break
            before, moved = (sum(len(q.todo) for q in active), dict(picks)), False
            build = run_round(active, crates)
            moved = judge(build, active, first, picks, older, notes, clippy)
            if not moved and before == (sum(len(q.todo) for q in active), picks):
                for unit in sorted(first.todo):
                    first.result(unit, "cargo failed:\n" + clip(build.stderr or "it did not build this", 3000), True)
            pending = [q for q in pending if q.todo is None or q.todo]


def judge(build, active, first, picks, older, notes, clippy):
    """Answers those whose own files do not compile, and takes older versions of others' for the first question."""
    moved = False
    compiled(build.libs, picks)
    for q in active:
        for unit in sorted(q.todo):
            bad = sorted(build.culprits(unit))
            for c in bad:
                if c in build.broken_libs():
                    learn("clippy" if clippy else "lib", c, picks, build)
            if not bad:  # Cargo stopped before it came to this one.
                continue
            stuck = not older or not all(moves(c, q.own, picks, older, *build.fault(c)[1:]) for c in bad)
            if stuck and older and q.unsure:
                q.unsure = False
                q.own = {p for p in q.own if not touched(p, 180)}
                moved = True
            elif stuck:
                q.result(unit, errors_for(unit, bad, build, picks, older), True)
            elif q is first:
                for c in bad:
                    replace(c, q.own, picks, older, notes, build.fault(c))
    return moved


def errors_for(unit, bad, build, picks, older):
    text = "\n".join(messages(build.errors, set(bad), 12)) or clip(build.stderr, 3000)
    names = ", ".join(bad)
    own = "" if unit[0] in bad else f"{unit[0]} was not built, because "
    head = f"{own}{names} {'does' if len(bad) == 1 else 'do'} not compile"
    if older:
        within = {p for b in bad for p in closure(b)} - {p for b in bad for p in build.places.get(b, ())}
        others = sorted(p for p in within if picks.get(p) != older["crates"].get(p))
        if others:
            head += f" (changed too since all compiled together: {', '.join(others[:8])}{' and more' if len(others) > 8 else ''})"
    return f"{head}:\n{text}"


def run_round(active, crates):
    """One build for these questions. Answers what it can."""
    kind = GROUPS.get(active[0].asked["kind"], active[0].asked["kind"])
    left = {u for q in active for u in q.todo}
    if kind == "clippy":
        names = sorted({u[0] for u in left} | {WIDEST})
        build = Build(crates).run("clippy", "--all-targets", "--keep-going", *[w for n in names for w in ("-p", n)])
        for q in active:
            for unit in sorted(q.todo):
                if build.success or build.errors and not build.culprits(unit):
                    found = [t for u, texts in build.warnings.items() if u[0] == unit[0] for t in texts]
                    if q.own and not q.unsure:  # Others see to theirs.
                        found = [t for t in found if not build.part_of_text[t] or build.part_of_text[t] & q.own]
                    warnings = messages({unit: found}, {unit[0]}, 20)
                    where = {p for t in found for p in build.part_of_text[t]}
                    q.result(unit, "\n".join(warnings), bool(warnings), where=where)
        return build
    if kind == "program":
        step_aside(DEBUG / "nexis.exe")
        # The test program makes cargo choose the features it uses for tests.
        for unit in sorted(left):
            words = APP_WORDS if unit[1] == "bin" else ["-p", unit[0], "--example", unit[2], *APP_WORDS[:2], *APP_WORDS[4:]]
            build = Build(crates).run("build", "--keep-going", "-p", WIDEST, *words)
            for q in active:
                if unit in q.todo and unit in build.programs:
                    q.result(unit, f"start this copy: {copy_of(build.programs[unit])}", False)
            if unit not in build.programs:
                break
        return build
    return run_tests(active, crates, left)


# Tests go on while the next build runs.
POOL, RUNNING = ThreadPoolExecutor(TESTS_AT_ONCE), set()


def tests_done():
    """Waits for the tests that still run."""
    while RUNNING:
        done, _ = wait(set(RUNNING))
        RUNNING.difference_update(done)


def run_tests(active, crates, left):
    shared, later, held = {}, [], []

    def start(unit, exe):
        # Not beside a build that needs the memory.
        if free_memory() < PLENTY:
            held.append((unit, exe))
        else:
            begin(unit, exe)

    def begin(unit, exe):
        for q in active:
            if unit not in q.todo:
                continue
            q.todo.discard(unit)
            kind, args, env = q.asked["kind"], q.asked["args"], q.asked["env"]
            if unit[0] == WIDEST and unit[1] == "bin" and kind == "test" and not any(map(walks, args)):
                args = [*args, "--skip", WALK]
            if kind == "build":
                q.result(unit, "", False, (0, 0, 0, []))
            elif kind == "measure":
                later.append((q, unit, exe))
            else:
                key = (unit, tuple(args), tuple(sorted(env.items())))
                limit = MEASURE_LIMIT if any(map(walks, args)) else TEST_LIMIT
                if key not in shared:
                    shared[key] = POOL.submit(run_program, crates, unit, exe, args, env, limit)
                    RUNNING.add(shared[key])
                shared[key].add_done_callback(lambda f, q=q, unit=unit: tell(q, unit, f))

    def tell(q, unit, future):
        try:
            q.result(unit, *future.result())
        except Exception as e:
            q.result(unit, f"{unit[0]} {unit[2]}: could not be run: {e}", True)

    build = Build(crates, start).run("test", "--no-run", "--no-fail-fast", *select(left))
    for unit, exe in held:
        begin(unit, exe)
    if later:
        tests_done()
    for q, unit, exe in later:
        q.result(unit, *run_program(crates, unit, exe, q.asked["args"], q.asked["env"], MEASURE_LIMIT))
    return build


def settle(root, picks, older, stop=None):
    """Finds the newest versions with which everything compiles. Gives (tree, notes), or None and why not."""
    notes = {}
    if older:
        skip_known(("lib", "any"), set(), picks, older, notes)
    rounds = 0
    while True:
        rounds += 1
        if older and rounds > 15:
            older = older | dict(good={})
        crates = ready(root, set(), picks, older, notes)
        build = Build(crates)
        build.stop = stop
        # Finds every error without the slow part, writing and linking programs.
        build.run("check", "--keep-going", "--all-targets", *[w for n in sorted(crates.packages) for w in ("-p", n)])
        compiled(build.libs, picks)
        if build.stopped:
            return None, "stopped"
        bring_back()
        if build.success:
            lock = git("hash-object", "-w", str(TREE / "Cargo.lock"))
            return compose(root, picks, lock), notes
        libs = build.broken_libs()
        bad = libs or {u[0] for u in build.errors} or build.culprits((WIDEST, "bin", "nexis"))
        for c in bad:
            learn("lib" if c in libs else "any", c, picks, build)
        if not older or not any(
            [replace(c, set(), picks, older, notes, build.fault(c)) for c in sorted(bad)]
        ):
            text = "\n".join(messages(build.errors, bad, 5)) or clip(build.stderr, 3000)
            return None, f"{', '.join(sorted(bad))} does not compile, not even with older versions:\n{text}"


def advance(tree, stop=None):
    """Moves the base forward. None when it was stopped."""
    # The first base is the first moment in which everything compiles.
    done, notes = settle(tree, versions(tree), load_base() if BASE.exists() else None, stop)
    if done:
        keep_versions(BASE, done)
    elif notes == "stopped":
        return None
    else:
        print(time.strftime("%H:%M:%S"), clip(notes, 600), flush=True)
    return done, notes


def do_settle(batch):
    """Names a tree in which everything compiles; with `drop`, one without the present versions of these crates."""
    for asked in batch:
        q = Question(asked)
        if not asked.get("drop"):
            tree, notes = advance(snapshot())
        else:
            older, before = load_versions(GREEN), versions(asked["tree"])
            picks, dropped = dict(before), {}
            prepare(asked["tree"], picks)
            for p in asked["drop"]:
                places = [p] if ":" in p else []
                replace(crate_of(p), set(), picks, older, dropped, ("", places, []), what="fails tests or clippy")
            if picks == before:
                q.answer("the versions of the last green check fail too", True)
                continue
            tree, notes = settle(asked["tree"], picks, older)
            if tree:
                notes = dropped | notes
                after = versions(tree)
                there = sorted({crate_of(p) for p in after})
                q.data["moved"] = [c for c in there if state("", c, before) != state("", c, after)]
        if tree:
            q.data |= dict(tree=tree, notes=list(notes.values()))
        q.answer(tree or notes, not tree)


def do_present(batch):
    """Compiles the files as they are now, without older versions, and lists every error by the owner of its file."""
    for tree in dict.fromkeys(asked.get("tree") for asked in batch):
        look_at([asked for asked in batch if asked.get("tree") == tree], tree or snapshot())


def tell(who, text):
    """Leaves a message that the build agent sends."""
    TELL.mkdir(exist_ok=True)
    write(TELL / f"{who.replace(':', '-')}-{time.time_ns()}.txt", text)


def stand(by_owner):
    """An error that stays in a file for five minutes is told to its owner, once."""
    known, now = load(STANDING, {}), time.time()
    found = {}
    for who, errors in by_owner.items():
        for e in errors:  # Without the line, which moves.
            key = f"{who} {re.sub(r':[0-9]+:[0-9]+:', ':', e, count=1)}"
            found[key] = known.get(key) or dict(first=now, told=False)
            found[key] |= dict(who=who, text=e)
    due = {}
    for e in found.values():
        if not e["told"] and now - e["first"] > 300:
            e["told"] = True
            due.setdefault(e["who"], []).append(e["text"])
    write(STANDING, json.dumps(found))
    for who, texts in due.items():
        tell(who, "does not compile for more than five minutes:\n" + "\n".join(texts[:12]))


def tested(text):
    """All tests of the base ran: who has new failures, and is it better than before?"""
    now, unit = {}, None
    for line in text.splitlines():
        if m := re.match(r"(ed-[\w-]+)(?: (\S+))?: \d+ passed", line):
            crate, program = m[1], m[2]
            unit = (crate, "lib" if program in (None, "nexis") else "test", program or "")
        elif unit and (m := re.match(r"  FAILED (\S+)", line)):
            part = part_of_test(unit, m[1])
            whose = next((n for n in OWNERS if part in owned(n)), part)
            now[f"{unit[0]} {unit[2]} {m[1]}"] = whose
        elif m := re.match(r"(ed-[\w-]+)[^:]*: (STOPPED after|ended with code)", line):
            now[line[:160]] = next((n for n in OWNERS if m[1] in owned(n)), m[1])
    before = load(FAILING, None)
    tree = load(CHECKED, {}).get("tree")
    if before is not None:
        fresh = {}
        for name, whose in now.items():
            if name not in before["tests"]:
                fresh.setdefault(whose, []).append(name)
        for whose, names in fresh.items():
            tell(whose, "newly failing tests:\n" + "\n".join(sorted(names)[:20]))
    if before is None or not now or len(now) < len(before["tests"]):
        tell("lead", f"tree {tree}: {len(now)} tests fail")
    write(FAILING, json.dumps(dict(tests=now, tree=tree, at=time.strftime("%d. %H:%M"))))


def look_at(batch, tree):
    picks = versions(tree)
    crates = ready(tree, set(), picks, dict(crates={}, good={}, at={}), notes := {})
    build = Build(crates)
    build.run("check", "--keep-going", "--all-targets", *[w for n in sorted(crates.packages) for w in ("-p", n)])
    compiled(build.libs, picks)
    for c in build.broken_libs():
        learn("lib", c, picks, build)
    bring_back()
    by_owner = {}
    for text in dict.fromkeys(t for list_ in build.errors.values() for t in list_):
        for part in build.part_of_text.get(text) or {"?"}:
            whose = next((n for n in OWNERS if part in owned(n)), part)
            at = re.search(r"--> (\S+)", text)
            by_owner.setdefault(whose, []).append(f"{at[1] if at else part}: {text.splitlines()[0][:220]}")
    stand(by_owner)
    waiting = sorted(set(crates.packages) - build.libs)
    lines = [f"{who}:\n" + "\n".join(f"  {e}" for e in sorted(set(errors))) for who, errors in sorted(by_owner.items())]
    text = "\n".join([*notes.values(), *lines])
    if build.success:
        began = SNAPPED.get(tree, 0)
        tree = compose(tree, picks, git("hash-object", "-w", str(TREE / "Cargo.lock")))
        SNAPPED[tree] = began
        keep_versions(BASE, tree)
        text = "\n".join([f"The present files compile and are the base now: tree {tree}", *notes.values()])
    else:
        text = f"{text or clip(build.stderr, 3000)}\nNot built (these, or what they need): {' '.join(waiting)}"
    write(ERRORS, f"{time.strftime('%H:%M:%S')} {text}\n".replace(str(TREE), str(ROOT)))
    for asked in batch:
        q = Question(asked)
        q.data["tree"] = tree
        q.answer(text, not build.success)


def do_doc(batch):
    for asked in batch:
        q = Question(asked)
        tree = asked.get("tree") or snapshot()
        crates = prepare(tree, versions(tree))
        libs = [n for n in crates.named(asked["crates"]) if any(u[1] == "lib" for u in crates.tests(n))]
        if not libs:
            q.answer("no doc tests", False)
            continue
        cmd = [cargo_path(), "test", "--doc", "--no-fail-fast", "--offline", "-j", jobs()]
        cmd += [w for n in [WIDEST, *libs] for w in ("-p", n)]
        got = subprocess.run(
            cmd, cwd=TREE, env=cargo_env(), capture_output=True, encoding="utf-8", errors="replace",
            creationflags=BELOW_NORMAL,
        )
        counts = [tuple(map(int, m.groups()[:3])) for m in RESULT.finditer(got.stdout)]
        text = f"doc tests: {sum(c[0] for c in counts)} passed, {sum(c[1] for c in counts)} failed"
        if got.returncode:
            text += "\n" + clip(got.stdout[-3000:] + got.stderr[-3000:], 6000)
            q.data["failed"] = sorted(set(re.findall(r"-p (ed-[\w-]+) --doc", got.stderr)))
        q.answer(text, got.returncode != 0)


def copy_of(program):
    """A copy to start, so that the next build can replace the program."""
    program = Path(program)
    stamp = time.strftime("%d-%H%M%S", time.localtime(program.stat().st_mtime))
    copy = APP / f"{program.stem}-{stamp}.exe"
    if not copy.exists():
        for old in sorted(APP.glob(f"{program.stem}-*.exe"), key=lambda p: p.stat().st_mtime)[:-2]:
            try:
                old.unlink()
            except OSError:
                pass  # Still running.
        shutil.copyfile(program, copy)
    return copy


def step_aside(program):
    """Moves a program that somebody runs out of the way of the next build."""
    try:
        with open(program, "r+b"):
            pass
    except PermissionError:
        os.replace(program, f"{program}.{time.time_ns()}.running")
    except OSError:
        pass


APP_WORDS = ["-p", "ed-store", "--bin", "nexis", "--test", "store"]
OLD_COPIES = ("nexis-user-*.exe", "nexis.running-*.exe", "nexis-inuse-*.exe", "ed-app*.exe", "*.running")
HOUR = 3600
ENOUGH, TOO_LITTLE = 12e9, 8e9


def free():
    return shutil.disk_usage(ROOT).free


def in_use(program):
    """Windows does not let anybody write to a program that runs."""
    try:
        with open(program, "r+b"):
            return False
    except OSError:
        return True


def newest_file(folder):
    return max((os.stat(os.path.join(at, n)).st_mtime for at, _, names in os.walk(folder) for n in names), default=0)


def unused():
    """What only our own crates need and no build used for an hour, the oldest first: (time, folder)."""
    now, used, old, spans = time.time(), load(USED, {}), [], []
    most = HOUR if free() > TOO_LITTLE + 1.5e9 else HOUR / 4
    for path in (DEBUG / "build").glob("ed-*/*"):
        last = max(used.get(f"{path.parent.name}/{path.name}", 0), path.stat().st_mtime, newest_file(path))
        if now - last > most:
            old.append((last, path))
        else:
            # The incremental folder of this version was written while it was compiled.
            began = path / "fingerprint" / "invoked.timestamp"
            if began.exists():
                spans.append((began.stat().st_mtime - 60, newest_file(path) + 60))
    for path in (DEBUG / "incremental").iterdir():
        last = path.stat().st_mtime
        if now - last > most and not any(a <= last <= b for a, b in spans):
            old.append((last, path))
    return sorted(old)


def make_room(seconds, stop=lambda: False):
    """Removes what is not used, for so long at most. Gives a line about it."""
    before, began, count, old = free(), time.time(), 0, unused()
    for program in {p for pattern in OLD_COPIES for p in DEBUG.glob(pattern) if not in_use(p)}:
        program.unlink(missing_ok=True)
    for _, path in old:
        if time.time() - began > seconds or stop():
            break
        if any(in_use(p) for p in path.glob("out/*.exe*")):
            continue
        # Without its fingerprint cargo does not take a half removed version for a whole one.
        shutil.rmtree(path / "fingerprint", ignore_errors=True)
        shutil.rmtree(path, ignore_errors=True)
        count += 1
    text = f"removed {count} of {len(old)} unused versions, {(free() - before) / 1e9:.1f} GB; {free() / 1e9:.1f} GB free"
    print(time.strftime("%H:%M:%S"), text, flush=True)
    return text


def do_clean(batch):
    for asked in batch:
        q = Question(asked)
        if "--remove" in asked["args"]:
            q.answer(make_room(600), False)
        else:
            old = unused()
            write(HOME / "clean.txt", "\n".join(f"{time.strftime('%d. %H:%M', time.localtime(t))} {p}" for t, p in old))
            q.answer(f"{len(old)} folders not used for an hour, listed in {HOME / 'clean.txt'}", False)


HANDLERS = dict(clean=do_clean, test=do_units, clippy=do_units, program=do_units, doc=do_doc, settle=do_settle, present=do_present)
GROUPS = dict(build="test", measure="test", app="program", example="program")


# When cargo or a test last gave a sign of life.
SIGN = [time.time()]


def at_work():
    try:
        return time.time() - BUSY.stat().st_mtime < 60
    except OSError:
        return False


def keep():
    """Runs the queue and ends when it ends, also when it hangs."""
    if alive() and BEAT.read_text() != "0":
        print("The queue is already running.")
        return 1
    BEAT.unlink(missing_ok=True)
    began, quiet = time.time(), 0
    p = subprocess.Popen([sys.executable, "-u", __file__, "work"], cwd=ROOT)
    while p.poll() is None:
        time.sleep(2)
        # One that was told to end still finishes its build, and says so with BUSY.
        quiet = 0 if alive() or at_work() else quiet + 1
        if time.time() - began > 120 and quiet > 10:
            print(time.strftime("%H:%M:%S"), "The queue hung and is started again.", flush=True)
            kill(p)
            break
    BEAT.write_text("0")
    return p.wait()


def serve():
    for folder in (QUEUE, TAKEN, DONE, OUT, APP):
        folder.mkdir(parents=True, exist_ok=True)
    me = str(os.getpid())
    busy, replaced = threading.Event(), threading.Event()
    BEAT.write_text(me)
    LOG.touch()

    def beat():
        while True:
            try:
                # Without a sign for longer than any test may take it does not say that it lives, and is replaced.
                lives = not busy.is_set() or time.time() - SIGN[0] < MEASURE_LIMIT + 300
                if BEAT.read_text() != me:
                    replaced.set()
                elif lives:
                    os.utime(BEAT)
                if busy.is_set() and lives:
                    BUSY.touch()
            except OSError:
                pass
            time.sleep(5)

    threading.Thread(target=beat, daemon=True).start()
    # The queue before this one finishes what it has begun, unless it is gone.
    while BUSY.exists() and time.time() - BUSY.stat().st_mtime < 30:
        time.sleep(1)
    BUSY.unlink(missing_ok=True)
    for path in HOME.glob("*.index*"):
        if time.time() - path.stat().st_mtime > 3600:
            path.unlink(missing_ok=True)
    for path in TAKEN.glob("*.json"):
        os.replace(path, QUEUE / path.name)
    print("The build queue is running.", flush=True)
    tried, looked, cleaned = "", 0, 0
    checked = CHECKED.stat().st_mtime if CHECKED.exists() else 0
    while not replaced.is_set():
        waiting = []
        for path in sorted(QUEUE.glob("*.json")):
            try:
                asked = json.loads(path.read_text(encoding="utf-8"))
                if asker_gone(asked):
                    path.unlink()
                else:
                    waiting.append((path, asked))
            except (OSError, ValueError):
                pass
        # With the file "hold" there, all but looks at the present files and work on a named tree has to wait.
        hold = HOLD.exists()
        if hold:
            waiting = [w for w in waiting if w[1]["kind"] == "present" or w[1].get("tree")]
        now = time.time()
        # Tests asked for by name are quick: before the others, unless one has waited for five minutes.
        waits = lambda w: now - int(w[1]["id"].split("-")[0]) / 1e9
        waiting.sort(key=lambda w: (not w[1].get("stop"), waits(w) < 300, waits(w) < 300 and not named(w[1])))
        # Every two minutes the present files are compiled as they are, if any has changed.
        stopping = waiting and waiting[0][1].get("stop")
        # Not by itself while there is little memory: the user works at this PC.
        if not hold and not stopping and now - looked > LOOK_EVERY and free_memory() > SPARE:
            try:
                if (tree := snapshot()) != tried:
                    SIGN[0] = now
                    BUSY.touch()
                    busy.set()
                    look_at([], tree)
                    tried = tree
            except Exception:
                print(traceback.format_exc(), flush=True)
            looked = time.time()
            if not RUNNING:  # Or it would seem to hang when nobody asks for long.
                busy.clear()
                BUSY.unlink(missing_ok=True)
            continue
        # All tests of the base, when it is new and nobody waits, or it is long ago.
        base, ago = load(BASE, {}).get("tree"), now - checked
        if not hold and not stopping and not NO_FULL.exists() and base and base != load(CHECKED, {}).get("tree") and ago > (TEST_EVERY if waiting else TEST_IDLE):
            checked = now
            write(CHECKED, json.dumps(dict(tree=base)))
            ask("test", ["all"], tree=base, auto=True)
            continue
        if not waiting:
            time.sleep(0.3)
            continue
        SIGN[0] = time.time()
        BUSY.touch()
        busy.set()
        if free() < ENOUGH and time.time() - cleaned > 60:
            make_room(30 if free() > 6e9 else 120)
            cleaned = time.time()
        # The one that waits longest, and all others that go with it.
        group = lambda asked: GROUPS.get(asked["kind"], asked["kind"])
        now = group(waiting[0][1])
        batch = []
        for path, asked in waiting:
            if group(asked) == now and bool(named(asked)) >= bool(named(waiting[0][1])):
                os.replace(path, TAKEN / path.name)
                batch.append(asked)
        try:
            if free() < TOO_LITTLE and now != "clean":
                text = f"not built: only {free() / 1e9:.1f} GB are free on the disk and nothing more can be removed"
                for asked in batch:
                    Question(asked).answer(text, True)
                batch = []
            HANDLERS[now](batch)
        except Exception as e:
            print(traceback.format_exc(), flush=True)
            tests_done()
            for asked in batch:
                path = TAKEN / f"{asked['id']}.json"
                if not path.exists():
                    continue
                asked["again"] = asked.get("again", 0) + 1
                if asked["again"] > 3:
                    Question(asked).answer(f"the build queue failed: {e}", True)
                else:  # Its own trouble sends nobody away.
                    path.unlink()
                    write(QUEUE / path.name, json.dumps(asked))
            time.sleep(5)
        RUNNING.difference_update([f for f in RUNNING if f.done()])
        if not RUNNING:
            busy.clear()
            BUSY.unlink(missing_ok=True)
    tests_done()
    busy.clear()
    BUSY.unlink(missing_ok=True)
    print("Another queue has taken over.")
    return 0


if __name__ == "__main__":
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(client(sys.argv[1:]))
