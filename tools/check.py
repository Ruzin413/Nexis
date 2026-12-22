"""The one place where Nexis is built and tested.

Several agents work in this checkout. Each asks here instead of calling cargo.
One queue takes every question that waits, builds once for all of them, and
always with the same library features: another choice of `-p` crates makes cargo
compile GPUI and everything above it once more.

It does not build in the checkout but in a copy of it (TREE below), so that a
crate somebody is in the middle of only stops its own author: for all others the
copy gets the last version of that crate that compiled with the rest (the base).
Versions of crates are git trees; nothing is ever committed.

  python tools/check.py test ed-docx ed-model        build and test these crates
  python tools/check.py test ed-docx -- refs::       only tests with "refs::" in the name
  python tools/check.py test ed-formula --only names,lib
                                                     only these test programs
  python tools/check.py test ed-formula --only speed -- --include-ignored --nocapture
                                                     a measurement: runs with nothing else running
  python tools/check.py build ed-docx                compile it and its tests, run nothing
  python tools/check.py clippy ed-docx ed-model
  python tools/check.py app [ed-docx]                build Nexis; prints the path of a copy to start;
                                                     with your crates as they are now, or not at all
  python tools/check.py example ed-ui preview        the same for an example
  python tools/check.py all                          every test, and clippy, for the newest versions
                                                     that compile and pass; names them as a git tree
  python tools/check.py watch                        waits for changes, then "all"
  python tools/check.py status                       the last result of every crate
  python tools/check.py clean [--remove]             lists what no build of the queue uses any more
                                                     and is older than a day; --remove deletes it
  python tools/check.py serve [--force]              the queue itself; --force takes over from another

The answer ends with 0 when all is well, 1 when something failed, 3 when the
queue is not running.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
import traceback
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(os.environ.get("NEXIS_CHECK_ROOT") or Path(__file__).resolve().parent.parent)
TREE = Path(os.environ.get("NEXIS_CHECK_TREE") or Path(os.environ["LOCALAPPDATA"]) / "nexis-build" / "tree")
HOME = ROOT / "target" / "checks"
QUEUE, TAKEN, DONE, OUT, APP = (HOME / name for name in ("queue", "taken", "done", "out", "app"))
BEAT, STATUS, LOG = HOME / "beat", HOME / "status.json", HOME / "log.txt"
BUSY, FULL = HOME / "busy", HOME / "full.json"
BASE, GREEN, HELD = HOME / "base.json", HOME / "green.json", HOME / "held.json"
# Its libraries' features cover those of every other crate.
WIDEST = "ed-app"
JOBS = "4"
TESTS_AT_ONCE = 4
TEST_LIMIT, MEASURE_LIMIT = 180, 900
BELOW_NORMAL = getattr(subprocess, "BELOW_NORMAL_PRIORITY_CLASS", 0)


def cargo_path():
    return shutil.which("cargo") or str(Path.home() / ".cargo" / "bin" / "cargo.exe")


def write(path, text):
    """Whole or not at all, as others wait for the file."""
    part = path.with_suffix(".part")
    part.write_text(text, encoding="utf-8")
    os.replace(part, path)


def clip(text, limit):
    return text if len(text) <= limit else text[:limit] + f"\n  ... {len(text) - limit} more characters"


# --- asking -----------------------------------------------------------------


def alive():
    try:
        return time.time() - BEAT.stat().st_mtime < 90
    except OSError:
        return False


def ask(kind, crates, only=(), args=(), **more):
    """Puts a question in the queue and gives its id."""
    QUEUE.mkdir(parents=True, exist_ok=True)
    env = {k: v for k, v in os.environ.items() if k.startswith(("ED_", "NX_", "NEXIS"))}
    ident = f"{time.time_ns()}-{os.getpid()}"
    question = dict(id=ident, kind=kind, crates=list(crates), only=list(only), args=list(args), env=env, **more)
    write(QUEUE / f"{ident}.json", json.dumps(question))
    return ident


def wait_for(ident):
    path = DONE / f"{ident}.json"
    while True:
        if path.exists():
            answer = json.loads(path.read_text(encoding="utf-8"))
            path.unlink(missing_ok=True)
            return answer
        if not alive():
            (QUEUE / f"{ident}.json").unlink(missing_ok=True)
            text = "The build queue is not running. Wait a minute and ask again; the build agent restarts it."
            return dict(code=3, text=text, data={})
        time.sleep(0.3)


def answer_of(ident):
    answer = wait_for(ident)
    print(answer["text"].rstrip() + "\n")
    return answer["code"]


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
        return serve()
    if kind == "status":
        return show_status()
    only = []
    if "--only" in rest:
        at = rest.index("--only")
        only = [n for n in rest[at + 1].split(",") if n]
        del rest[at : at + 2]
    names = [n if n.startswith("ed-") or n == "all" else f"ed-{n}" for n in rest]
    if kind == "all":
        return full()
    if kind == "watch":
        return watch()
    if kind == "app":
        waiting = [ask("app", names)]
    elif kind == "clean" and rest in ([], ["--remove"]):
        waiting = [ask("clean", [], args=rest)]
    elif kind == "example" and len(rest) == 2:
        waiting = [ask("example", names[:1], rest[1:])]
    elif kind in ("test", "build", "clippy") and names:
        measure = kind == "test" and any("ignored" in a or a == "--nocapture" for a in args)
        waiting = [ask("measure" if measure else kind, names, only, args)]
    else:
        print(__doc__)
        return 2
    return max(answer_of(ident) for ident in waiting)


def git(*words, index="index", given=None):
    """With an index of its own, so that the real one stays as it is."""
    env = os.environ | {"GIT_INDEX_FILE": str(HOME / index)}
    # As bytes: Python would write line ends git does not want.
    given = None if given is None else given.encode()
    got = subprocess.run(["git", *words], cwd=ROOT, env=env, input=given, capture_output=True)
    if got.returncode:
        raise RuntimeError(got.stderr.decode(errors="replace"))
    return got.stdout.decode(errors="replace").strip("\n")


def snapshot(index="index"):
    """The files as they are now, as a git tree. Nothing is committed."""
    for left in (3, 2, 1, 0):
        try:
            if not (HOME / index).exists():
                git("read-tree", "HEAD", index=index)
            git("add", "-A", index=index)
            return git("write-tree", index=index)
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
            keep_versions(GREEN, versions(tree))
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
    return os.environ | {"CARGO_TERM_COLOR": "never", "CARGO_TARGET_DIR": str(ROOT / "target")}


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


def kill(p):
    subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True)


class Build:
    """One run of cargo and what it reported."""

    def __init__(self, crates, on_program=None):
        self.crates, self.on_program = crates, on_program
        self.errors, self.warnings = {}, {}
        self.libs, self.programs = set(), {}
        self.files = set()
        self.stop, self.stopped = None, False
        self.success, self.stderr = False, ""

    def run(self, *cmd, after=()):
        full = [cargo_path(), *cmd, "-j", JOBS, "--offline", "--message-format", "json", *after]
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
                lines.append(line)
                # Crates of this workspace come with their path, those from outside without.
                foreign = re.match(r"\s*(?:Compiling|Checking) (\S+) v[^(]*$", line)
                if foreign and (foreign[1] == "gpui" or os.environ.get("NEXIS_CHECK_STRICT")):
                    kill(p)
                    lines.append(f"error: stopped, as cargo began to compile {foreign[1]} again; tell the build agent\n")
                    print(lines[-1], flush=True)

        reader = threading.Thread(target=read, daemon=True)
        reader.start()
        if self.stop:
            threading.Thread(target=self.watch_over, args=(p,), daemon=True).start()
        for line in p.stdout:
            try:
                self.take(json.loads(line))
            except ValueError:
                pass
        self.success = p.wait() == 0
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
        elif m["reason"] == "compiler-artifact":
            if m["profile"]["test"]:
                if m["executable"] and self.on_program:
                    self.on_program(unit, m["executable"])
            elif m["executable"]:
                self.programs[unit] = m["executable"]
            elif unit[1] == "lib":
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

    def named(self, crate):
        """The crates of which the errors in this one speak."""
        text = "\n".join(messages(self.errors, {crate}, 100))
        found = re.findall(r"\bed_\w+", text) + re.findall(r"crates[\\/]([\w-]+)", text)
        return {n.replace("_", "-") if n.startswith("ed_") else f"ed-{n}" for n in found} - {crate}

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


class Question:
    def __init__(self, asked, units=()):
        self.asked, self.notes, self.data = asked, {}, {}
        self.units = self.left = None
        # The crates that must be as they are now; any other may be older.
        self.own = set() if asked.get("tree") or "all" in asked["crates"] else set(asked["crates"])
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
        if not units:
            raise RuntimeError("there are no such test programs")
        self.units, self.left = units, set(units)

    def result(self, unit, text, failed, counts=None):
        """Takes what came out for one test program; the last one answers."""
        with ANSWERING:
            if unit not in self.left:
                return
            self.left.discard(unit)
            self.parts[unit] = text
            self.failed |= failed
            self.counts[unit] = counts
            if failed:
                self.data["failed"] = sorted({unit[0], *self.data.get("failed", ())})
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


def run_program(crates, unit, exe, args, env, limit):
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
        p.kill()
        out, _ = p.communicate()
        ended = f"stopped after {limit} s"
    path = OUT / f"{crate}-{name}.txt"
    try:
        path.write_text(out, encoding="utf-8")
    except OSError:
        pass
    found = RESULT.search(out)
    if not found:
        ended = ended or f"ended with code {p.returncode & 0xFFFFFFFF:#x} before its tests were done"
        running = clip("\n".join(out.splitlines()[-30:]), 4000)
        return f"{title}: {ended} after {time.time() - began:.0f} s\n{running}", True, (0, 1, 0, [f"{name} ({ended})"])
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


def versions(tree):
    """The crates in a git tree, each with the id of its files."""
    lines = (line.split("\t") for line in git("ls-tree", f"{tree}:crates").splitlines())
    return {f"ed-{name}": what.split()[2] for what, name in lines if what.split()[1] == "tree"}


def compose(root, picks, lock=None):
    """A git tree with the files of `root`, but these versions of the crates."""
    crates = "".join(f"040000 tree {v}\t{c[3:]}\n" for c, v in picks.items() if v)
    lines = []
    for line in git("ls-tree", root).splitlines():
        if line.endswith("\tcrates"):
            line = f"040000 tree {git('mktree', given=crates)}\tcrates"
        elif line.endswith("\tCargo.lock") and lock:
            line = f"100644 blob {lock}\tCargo.lock"
        lines.append(line + "\n")
    return git("mktree", given="".join(lines))


def load_versions(path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except OSError:
        crates = versions("HEAD")
        return dict(crates=crates, at=dict.fromkeys(crates, "the last commit"))


def keep_versions(path, crates):
    """Remembers this set of versions and since when each is known."""
    old, now = load_versions(path), time.strftime("%H:%M")
    at = {c: old["at"][c] if old["crates"].get(c) == v else now for c, v in crates.items()}
    write(path, json.dumps(dict(crates=crates, at=at), indent=1))


def lay_out(tree):
    """Makes the copy hold exactly this git tree. What it writes gets the present time, as cargo goes by that."""
    TREE.mkdir(parents=True, exist_ok=True)
    if not (TREE / "target").exists():  # Some tests write to ../../target.
        subprocess.run(["cmd", "/c", "mklink", "/J", str(TREE / "target"), str(ROOT / "target")], capture_output=True)
    try:
        held = json.loads(HELD.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        held = {}
    wanted = {}
    for line in git("ls-tree", "-r", "-z", tree).split("\0"):
        if line:
            what, name = line.split("\t", 1)
            wanted[name] = what.split()[2]
    there = {}
    for at, folders, names in os.walk(TREE):
        if Path(at) == TREE and "target" in folders:
            folders.remove("target")
        for name in names:
            info = os.stat(os.path.join(at, name))
            path = os.path.relpath(os.path.join(at, name), TREE).replace("\\", "/")
            there[path] = [info.st_size, info.st_mtime_ns]
    for name in there.keys() - wanted.keys():
        (TREE / name).unlink()
    for at, folders, names in os.walk(TREE / "crates", topdown=False):
        if not os.listdir(at):  # Cargo takes an empty folder for a crate.
            os.rmdir(at)
    todo = [n for n, blob in wanted.items() if n not in there or held.get(n) != [blob, *there[n]]]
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
    held = json.loads(HELD.read_text(encoding="utf-8"))
    paths = [Path(at) / n for at, _, names in os.walk(TREE / "crates") for n in names]
    for path in [*paths, TREE / "Cargo.lock"]:
        name = path.relative_to(TREE).as_posix()
        info, old = path.stat(), held.get(name)
        if old and old[1:] == [info.st_size, info.st_mtime_ns]:
            continue
        there = ROOT / name
        if old:
            before = git("cat-file", "blob", old[0]) if there.exists() else None
            if before is None or there.read_text(encoding="utf-8", errors="replace").strip("\n") != before:
                continue
        elif there.exists() or not there.parent.parent.exists():
            continue
        there.parent.mkdir(exist_ok=True)
        shutil.copyfile(path, there)


NEEDS = {}
# What did not compile: a crate, with the versions of all it is built from.
BROKEN = {}


def state(mode, crate, picks):
    within = sorted({crate} | NEEDS.get(crate, set()))
    return (mode, crate, *(picks.get(c) for c in within))


def moves(crate, own, picks, older, named=()):
    """The crates to replace by their older version as `crate` does not compile; none if its author must see to it.

    `named` are the crates its errors speak of."""
    changed = {c for c in {crate} | NEEDS.get(crate, set()) if picks.get(c) != older.get(c)}
    if crate in changed:
        return set() if crate in own else {crate}
    going = changed - own
    return going & set(named) or going


def replace(crate, own, picks, older, notes, error, named=(), what="does not compile"):
    """Does that, and notes why. False when there is nothing to replace."""
    going, why = moves(crate, own, picks, older["crates"], named), f"{what}: {error}" if error else what
    for c in going:
        picks[c] = older["crates"].get(c)
        since = f"as of {older['at'][c]}" if c in older["at"] else "left out"
        whose = "its present version" if c == crate else f"{crate} with its present version"
        print(time.strftime("%H:%M:%S"), f"without the present {c}: {crate} {why}", flush=True)
        notes[c] = f"built with {c} {since}, because {whose} {why}"
    return bool(going)


def skip_known(modes, own, picks, older, notes):
    """Replaces what is known not to compile."""
    again = True
    while again:
        again = False
        for crate in list(picks):
            why = next((BROKEN[k] for m in modes if (k := state(m, crate, picks)) in BROKEN), None)
            if why and replace(crate, own, picks, older, notes, *why):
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
            why = " ".join(str(e).split())[:300]
            # Before there is a base, the last commit; a new crate is left out.
            older = older or load_versions(BASE)
            if not any([c not in own and replace(c, own, picks, older, notes, why) for c in named]):
                raise


def learn(mode, crate, picks, build):
    # Not when the linker ran out of memory or found a file in use.
    if "LNK1" not in str(build.errors) and "os error" not in build.stderr:
        BROKEN[state(mode, crate, picks)] = build.why(crate), build.named(crate)


# --- answering --------------------------------------------------------------


def do_units(batch):
    """Tests, builds, clippy and programs."""
    questions = [Question(a) for a in batch]
    trees = dict.fromkeys(q.asked.get("tree") for q in questions)
    for tree in trees:
        work([q for q in questions if q.asked.get("tree") == tree], tree)


def work(pending, fixed):
    root = fixed or snapshot()
    present = versions(root)
    older = None if fixed or not BASE.exists() else load_versions(BASE)
    clippy = pending[0].asked["kind"] == "clippy"
    modes = ("lib", "clippy") if clippy else ("lib",)
    while pending:
        # The question that waits longest decides; the others come along as far as their own crates are in.
        first, picks, notes = pending[0], dict(present), {}
        if older:
            skip_known(modes, first.own, picks, older, notes)
        while first in pending:
            try:
                crates = ready(root, first.own, picks, older, notes)
            except RuntimeError as e:
                first.answer(str(e), True)
                pending.remove(first)
                break
            active = []
            for q in list(pending):
                if any(picks.get(c) != present.get(c) for c in q.own):
                    continue
                try:
                    if q.units is None:
                        q.set_units(crates)
                except RuntimeError as e:
                    q.answer(str(e), True)
                    pending.remove(q)
                    continue
                within = {c for u in q.left for c in {u[0]} | NEEDS[u[0]]}
                q.notes |= {c: n for c, n in notes.items() if c in within}
                active.append(q)
            if first not in pending:
                break
            before = sum(len(q.left) for q in active), dict(picks)
            build = run_round(active, crates)
            bring_back()
            for q in active:
                for unit in sorted(q.left):
                    bad = sorted(build.culprits(unit))
                    for c in bad:
                        if c in build.broken_libs():
                            learn("clippy" if clippy else "lib", c, picks, build)
                    if not bad:  # Cargo stopped before it came to this one.
                        continue
                    if not older or not all(moves(c, q.own, picks, older["crates"]) for c in bad):
                        q.result(unit, errors_for(unit, bad, build, picks, older), True)
                    elif q is first:
                        for c in bad:
                            replace(c, q.own, picks, older, notes, build.why(c), build.named(c))
            if before == (sum(len(q.left) for q in active), picks):
                for unit in sorted(first.left):
                    first.result(unit, "cargo failed:\n" + clip(build.stderr or "it did not build this", 3000), True)
            pending = [q for q in pending if q.left is None or q.left]


def errors_for(unit, bad, build, picks, older):
    text = "\n".join(messages(build.errors, set(bad), 12)) or clip(build.stderr, 3000)
    names = ", ".join(bad)
    own = "" if unit[0] in bad else f"{unit[0]} was not built, because "
    head = f"{own}{names} {'does' if len(bad) == 1 else 'do'} not compile"
    if older:
        within = {c for b in bad for c in NEEDS[b]} - set(bad)
        others = sorted(c for c in within if picks.get(c) != older["crates"].get(c))
        if others:
            head += f" (changed too since all compiled together: {', '.join(others)})"
    return f"{head}:\n{text}"


def run_round(active, crates):
    """One build for these questions. Answers what it can."""
    kind = GROUPS.get(active[0].asked["kind"], active[0].asked["kind"])
    left = {u for q in active for u in q.left}
    if kind == "clippy":
        names = sorted({u[0] for u in left} | {WIDEST})
        build = Build(crates).run("clippy", "--all-targets", "--keep-going", *[w for n in names for w in ("-p", n)])
        for q in active:
            for unit in sorted(q.left):
                if build.success or build.errors and not build.culprits(unit):
                    warnings = messages(build.warnings, {unit[0]}, 20)
                    q.result(unit, "\n".join(warnings), bool(warnings))
        return build
    if kind == "program":
        step_aside(DEBUG / "nexis.exe")
        # The test program makes cargo choose the features it uses for tests.
        for unit in sorted(left):
            words = APP_WORDS if unit[1] == "bin" else ["-p", unit[0], "--example", unit[2]]
            build = Build(crates).run("build", "--keep-going", "-p", WIDEST, *words)
            for q in active:
                if unit in q.left and unit in build.programs:
                    q.result(unit, f"start this copy: {copy_of(build.programs[unit])}", False)
            if unit not in build.programs:
                break
        return build
    return run_tests(active, crates, left)


def run_tests(active, crates, left):
    pool = ThreadPoolExecutor(TESTS_AT_ONCE)
    shared, later = {}, []

    def start(unit, exe):
        for q in active:
            if unit not in q.left:
                continue
            kind, args, env = q.asked["kind"], q.asked["args"], q.asked["env"]
            if kind == "build":
                q.result(unit, "", False, (0, 0, 0, []))
            elif kind == "measure":
                later.append((q, unit, exe))
            else:
                key = (unit, tuple(args), tuple(sorted(env.items())))
                if key not in shared:
                    shared[key] = pool.submit(run_program, crates, unit, exe, args, env, TEST_LIMIT)
                shared[key].add_done_callback(lambda f, q=q, unit=unit: tell(q, unit, f))

    def tell(q, unit, future):
        try:
            q.result(unit, *future.result())
        except Exception as e:
            q.result(unit, f"{unit[0]} {unit[2]}: could not be run: {e}", True)

    build = Build(crates, start).run("test", "--no-run", "--no-fail-fast", *select(left))
    # The next round changes the files the tests read.
    pool.shutdown()
    for q, unit, exe in later:
        q.result(unit, *run_program(crates, unit, exe, q.asked["args"], q.asked["env"], MEASURE_LIMIT))
    return build


def settle(root, picks, older, stop=None):
    """Finds the newest versions with which everything compiles. Gives (tree, notes), or None and why not."""
    notes = {}
    if older:
        skip_known(("lib", "any"), set(), picks, older, notes)
    while True:
        crates = ready(root, set(), picks, older, notes)
        build = Build(crates)
        build.stop = stop
        # Finds every error without the slow part, writing and linking programs.
        build.run("check", "--keep-going", "--all-targets", *[w for n in sorted(crates.packages) for w in ("-p", n)])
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
            [replace(c, set(), picks, older, notes, build.why(c), build.named(c)) for c in sorted(bad)]
        ):
            text = "\n".join(messages(build.errors, bad, 5)) or clip(build.stderr, 3000)
            return None, f"{', '.join(sorted(bad))} does not compile, not even with older versions:\n{text}"


def advance(tree, stop=None):
    """Moves the base forward. None when it was stopped."""
    # The first base is the first moment in which everything compiles.
    done, notes = settle(tree, versions(tree), load_versions(BASE) if BASE.exists() else None, stop)
    if done:
        keep_versions(BASE, versions(done))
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
            for c in asked["drop"]:
                replace(c, set(), picks, older, dropped, "", what="fails tests or clippy")
            if picks == before:
                q.answer("the versions of the last green check fail too", True)
                continue
            tree, notes = settle(asked["tree"], picks, older)
            if tree:
                notes = dropped | notes
                after = versions(tree)
                q.data["moved"] = [c for c in after if state("", c, before) != state("", c, after)]
        if tree:
            q.data |= dict(tree=tree, notes=list(notes.values()))
        q.answer(tree or notes, not tree)


def do_doc(batch):
    for asked in batch:
        q = Question(asked)
        tree = asked.get("tree") or snapshot()
        crates = prepare(tree, versions(tree))
        libs = [n for n in crates.named(asked["crates"]) if any(u[1] == "lib" for u in crates.tests(n))]
        cmd = [cargo_path(), "test", "--doc", "--no-fail-fast", "--offline", "-j", JOBS]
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
DEBUG = ROOT / "target" / "debug"
OLD_COPIES = ("nexis-user-*.exe", "nexis.running-*.exe", "nexis-inuse-*.exe", "ed-app*.exe", "*.running")
DAY = 86400


class Folder:
    """What a folder holds: its size, its newest file and the identity of its files."""

    def __init__(self, path):
        self.path, self.size, self.newest, self.inodes, self.programs = path, 0, 0.0, set(), []
        for at, _, names in os.walk(path):
            self.newest = max(self.newest, os.stat(at).st_mtime)
            for name in names:
                file = os.path.join(at, name)
                info = os.stat(file)
                self.size += info.st_size
                self.newest = max(self.newest, info.st_mtime)
                self.inodes.add(info.st_ino)
                if name.endswith((".exe", ".dll", ".running")):
                    self.programs.append(file)

    def runs(self):
        return any(in_use(p) for p in self.programs)


def in_use(program):
    """Windows does not let anybody write to a program that runs."""
    try:
        with open(program, "r+b"):
            return False
    except OSError:
        return True


def do_clean(batch):
    """Asks cargo which files every kind of build uses now; the rest may go once it is a day old."""
    base = load_versions(BASE)["crates"]  # Compiles for certain.
    crates = prepare(compose(snapshot(), base), base)
    everything = [w for n in sorted(crates.packages) for w in ("-p", n)]
    libs = [w for n in sorted(crates.packages) if any(u[1] == "lib" for u in crates.tests(n)) for w in ("-p", n)]
    examples = [
        (n, t["name"]) for n, p in crates.packages.items() for t in p["targets"] if t["kind"] == ["example"]
    ]
    builds = [
        ("the tests", ["test", "--no-run", *everything], ()),
        ("everything", ["check", "--all-targets", *everything], ()),
        ("clippy", ["clippy", "--all-targets", "--keep-going", *everything], ()),
        ("the app", ["build", "-p", WIDEST, *APP_WORDS], ()),
        ("the doc tests", ["test", "--doc", *libs], ("--", "--list")),
        *((f"example {e}", ["build", "-p", WIDEST, "-p", n, "--example", e], ()) for n, e in examples),
    ]
    questions = [Question(a) for a in batch]
    files = set()
    for what, words, after in builds:
        build = Build(crates).run(*words, after=after)
        if not build.success:
            for q in questions:
                q.answer(f"nothing removed: {what} did not build, so what it uses is not known", True)
            return
        files |= build.files
    used, inodes = set(), set()
    for file in files:
        parts = Path(os.path.relpath(file, DEBUG)).parts
        if parts[0] == "build":
            used.add(parts[1:3])
        else:  # A second name of a file in build.
            inodes.add(os.stat(file).st_ino)
    now = time.time()
    keep, old = [], []
    for path in (DEBUG / "build").glob("*/*"):
        folder = Folder(path)
        if (path.parent.name, path.name) in used or folder.inodes & inodes:
            keep.append(folder)
        elif now - folder.newest > DAY:
            old.append(folder)
    # rustc leaves its incremental folder while it compiles the version it belongs to.
    spans = [(f.path / "fingerprint" / "invoked.timestamp", f) for f in keep if f.path.parent.name in crates.packages]
    spans = [(t.stat().st_mtime - 60, f.newest + 60) for t, f in spans if t.exists()]
    for path in (DEBUG / "incremental").iterdir():
        folder = Folder(path)
        if now - folder.newest > DAY and not any(a <= folder.newest <= b for a, b in spans):
            old.append(folder)
    copies = {p for pattern in OLD_COPIES for p in DEBUG.glob(pattern) if not in_use(p)}
    old = [f for f in old if not f.runs()]
    lines = [f"{len(keep)} versions in use, {sum(f.size for f in keep) / 1e9:.1f} GB"]
    for what, names in (("build", [f for f in old if "build" == f.path.parent.parent.name]),
                        ("incremental", [f for f in old if "incremental" == f.path.parent.name])):
        lines.append(f"{what}: {len(names)} folders not used, {sum(f.size for f in names) / 1e9:.1f} GB")
    lines += [f"copy: {p.name}, {p.stat().st_size / 1e6:.0f} MB" for p in sorted(copies)]
    write(HOME / "clean.txt", "\n".join(
        [f"keep {f.path}" for f in keep] + [f"old  {f.path} {f.size / 1e6:.1f} MB" for f in old]))
    lines.append(f"the whole list: {HOME / 'clean.txt'}")
    if any("--remove" in a["args"] for a in batch):
        before = shutil.disk_usage(ROOT).free
        for f in old:
            # Without its fingerprint cargo does not take a half removed version for a whole one.
            shutil.rmtree(f.path / "fingerprint", ignore_errors=True)
            shutil.rmtree(f.path, ignore_errors=True)
        for p in copies:
            p.unlink(missing_ok=True)
        lines.append(f"removed; {(shutil.disk_usage(ROOT).free - before) / 1e9:.1f} GB more free")
    for q in questions:
        q.answer("\n".join(lines), False)


HANDLERS = dict(clean=do_clean, test=do_units, clippy=do_units, program=do_units, doc=do_doc, settle=do_settle)
GROUPS = dict(build="test", measure="test", app="program", example="program")


def serve():
    for folder in (QUEUE, TAKEN, DONE, OUT, APP):
        folder.mkdir(parents=True, exist_ok=True)
    if alive() and "--force" not in sys.argv:
        print("The queue is already running.")
        return 1
    me = str(os.getpid())
    busy, replaced = threading.Event(), threading.Event()
    BEAT.write_text(me)
    LOG.touch()

    def beat():
        while True:
            try:
                if BEAT.read_text() == me:
                    os.utime(BEAT)
                else:
                    replaced.set()
                if busy.is_set():
                    BUSY.touch()
            except OSError:
                pass
            time.sleep(5)

    threading.Thread(target=beat, daemon=True).start()
    # The queue before this one finishes what it has begun, unless it is gone.
    while BUSY.exists() and time.time() - BUSY.stat().st_mtime < 30:
        time.sleep(1)
    BUSY.unlink(missing_ok=True)
    for path in TAKEN.glob("*.json"):
        os.replace(path, QUEUE / path.name)
    print("The build queue is running.", flush=True)
    tried, looked, ended = "", 0, time.time()
    while not replaced.is_set():
        waiting = []
        for path in sorted(QUEUE.glob("*.json")):
            try:
                waiting.append((path, json.loads(path.read_text(encoding="utf-8"))))
            except (OSError, ValueError):
                pass
        # The base moves on when nobody waits; after ten minutes without, it goes first.
        overdue = time.time() - ended > (600 if BASE.exists() else 60)
        if (overdue or not waiting) and time.time() - looked > 20:
            looked = time.time()
            try:
                if (tree := snapshot()) != tried:
                    BUSY.touch()
                    busy.set()
                    stop = lambda: replaced.is_set() or not overdue and any(QUEUE.glob("*.json"))
                    if advance(tree, stop) is not None:
                        tried, ended = tree, time.time()
            except Exception:
                print(traceback.format_exc(), flush=True)
                tried, ended = tree, time.time()
            busy.clear()
            BUSY.unlink(missing_ok=True)
            continue
        if not waiting:
            time.sleep(0.3)
            continue
        BUSY.touch()
        busy.set()
        # The one that waits longest, and all others that go with it.
        group = lambda asked: GROUPS.get(asked["kind"], asked["kind"])
        now = group(waiting[0][1])
        batch = []
        for path, asked in waiting:
            if group(asked) == now:
                os.replace(path, TAKEN / path.name)
                batch.append(asked)
        try:
            HANDLERS[now](batch)
        except Exception as e:
            print(traceback.format_exc(), flush=True)
            for asked in batch:
                if (TAKEN / f"{asked['id']}.json").exists():
                    Question(asked).answer(f"the build queue failed: {e}", True)
        busy.clear()
        BUSY.unlink(missing_ok=True)
    print("Another queue has taken over.")
    return 0


if __name__ == "__main__":
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="replace")
    sys.exit(client(sys.argv[1:]))
