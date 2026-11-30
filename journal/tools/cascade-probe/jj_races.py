"""Observations 5 and 10, the parts that need no model.

Observation 5: a program writes files while jj moves the workspace onto a new
base. Does any byte get lost? Observation 10: a stale workspace with unsaved
edits is brought up to date. Does every edit come back?

"Stale" means a workspace's files are behind its recorded commit:
https://docs.jj-vcs.dev/latest/working-copy/#stale-working-copy

Makes throwaway repositories, makes no network calls, deletes nothing outside
them. Run: python3 jj_races.py RUNS
"""
import ctypes, hashlib, json, os, pathlib, subprocess, sys, tempfile, time

RUNS = int(sys.argv[1]) if len(sys.argv) > 1 else 20
ENV = dict(os.environ, JJ_USER="probe", JJ_EMAIL="probe@example.com")
ROOT = pathlib.Path(tempfile.mkdtemp(prefix="kiki-races."))


def jj(cwd, *args, ok=True):
    r = subprocess.run(["jj", *args], cwd=cwd, env=ENV, capture_output=True, text=True)
    if ok and r.returncode:
        raise RuntimeError(f"jj {args}: {r.stderr}")
    return r.stdout + r.stderr


def rev(cwd, r):
    return subprocess.run(
        ["jj", "log", "--ignore-working-copy", "--no-graph", "-r", r, "-T", 'commit_id++"\\n"'],
        cwd=cwd, env=ENV, capture_output=True, text=True,
    ).stdout.split()


def pair(name, same_file):
    """A parent workspace A and a child workspace B on A's finished revision."""
    d = ROOT / name
    d.mkdir()
    jj(d, "git", "init", "p")
    p = d / "p"
    (p / "base.txt").write_text("base\n")
    (p / "shared.txt").write_text("".join(f"line {i}\n" for i in range(50)))
    # Many files make the move slow enough for a writer to land inside it.
    for i in range(300):
        (p / f"f{i}.txt").write_text(f"{i}\n" * 20)
    jj(p, "commit", "-m", "T0")
    jj(p, "workspace", "add", "-r", "@-", "../A")
    a = d / "A"
    (a / "a1.txt").write_text("a1\n")
    jj(a, "commit", "-m", "a1")
    jj(a, "workspace", "add", "-r", "@-", "../B")
    b = d / "B"
    (b / "b1.txt").write_text("b1\n")
    jj(b, "commit", "-m", "b1")
    for i in range(300):
        (a / f"f{i}.txt").write_text(f"changed {i}\n" * 20)
    if same_file:
        t = (a / "shared.txt").read_text().replace("line 40\n", "line 40 from parent\n")
        (a / "shared.txt").write_text(t)
    jj(a, "commit", "-m", "a2")
    return d, a, b, rev(a, "@-")[0], rev(b, "@-")[0]


WRITERS = {
    # Adds to the end of the file, as a log or ">>" does.
    "append": "import sys,time,os\nn=0\nwhile not os.path.exists(sys.argv[2]+'.stop'):\n n+=1\n f=open(sys.argv[1],'a'); f.write(f'w{n}\\n'); f.close(); open(sys.argv[2],'w').write(str(n)); time.sleep(0.002)\n",
    # Reads the whole file, then writes it back, as many editors and tools do.
    "rewrite": "import sys,time,os\nn=0\nwhile not os.path.exists(sys.argv[2]+'.stop'):\n n+=1\n s=open(sys.argv[1]).read(); open(sys.argv[1],'w').write(s+f'w{n}\\n'); open(sys.argv[2],'w').write(str(n)); time.sleep(0.002)\n",
    # Writes a new file and renames it over the old one.
    "rename": "import sys,time,os\nn=0\nwhile not os.path.exists(sys.argv[2]+'.stop'):\n n+=1\n s=open(sys.argv[1]).read(); t=sys.argv[1]+'.tmp'; open(t,'w').write(s+f'w{n}\\n'); os.replace(t,sys.argv[1]); open(sys.argv[2],'w').write(str(n)); time.sleep(0.002)\n",
}


libc = ctypes.CDLL(None, use_errno=True)


def renamex(a, b, flag):
    """macOS renamex_np: 2 swaps two names in one step, 4 refuses to replace."""
    if libc.renamex_np(os.fsencode(a), os.fsencode(b), flag):
        raise OSError(ctypes.get_errno(), f"{a} {b}")


def swap_move(d, b, b1, a2):
    """Move in a copy of the workspace, then swap each changed file in.

    Nothing is ever written over: the old file moves into the copy, with every
    byte written to it so far. Then jj's own record of the files is swapped too.
    """
    copy = d / "copy"
    # One call copies the whole folder. A file-by-file copy fails when another
    # program removes a temporary file while it runs.
    if libc.clonefile(os.fsencode(b), os.fsencode(copy), 0):
        raise OSError(ctypes.get_errno(), "clonefile")
    old = rev(b, "@")[0]
    out = jj(copy, "rebase", "-s", b1, "-d", a2, ok=False)
    new = rev(copy, "@")[0]
    paths = subprocess.run(["jj", "diff", "--ignore-working-copy", "--from", old, "--to", new, "-T",
                            'source.path() ++ "\\n" ++ target.path() ++ "\\n"'], cwd=copy, env=ENV, capture_output=True, text=True).stdout.split("\n")
    for x in sorted({x for x in paths if x}):
        live, made = b / x, copy / x
        for _ in range(50):  # another program may add or remove the file in between
            try:
                if made.exists() and live.exists():
                    renamex(made, live, 2)
                elif made.exists():
                    live.parent.mkdir(parents=True, exist_ok=True)
                    renamex(made, live, 4)
                elif live.exists():
                    made.parent.mkdir(parents=True, exist_ok=True)
                    renamex(live, made, 4)
                break
            except OSError:
                continue
        else:
            raise RuntimeError(f"gave up on {x}")
    renamex(copy / ".jj" / "working_copy", b / ".jj" / "working_copy", 2)
    return out


def race(i, writer, same_file, how):
    """One move with a writer running. Before the move, every file also gets a
    second name (a hard link) in a guard folder. If jj replaces a file instead of
    writing over it, late writes to the old one stay readable there.
    https://en.wikipedia.org/wiki/Hard_link
    """
    d, a, b, a2, b1 = pair(f"race-{how}-{writer}-{int(same_file)}-{i}", same_file)
    target, count = b / "shared.txt", d / "count"
    count.write_text("0")
    p = subprocess.Popen([sys.executable, "-c", WRITERS[writer], str(target), str(count)], stderr=subprocess.DEVNULL)
    time.sleep(0.05)
    jj(b, "st", ok=False)  # the save step
    guard = d / "guard"
    guard.mkdir()
    old_inode = target.stat().st_ino
    os.link(target, guard / "shared.txt")
    if writer == "append":  # jj must not write over the old file for the guard to work
        probe_inode = (b / "f1.txt").stat().st_ino
    t0 = time.time()
    out = jj(b, "rebase", "-s", b1, "-d", a2, ok=False) if how == "in place" else swap_move(d, b, b1, a2)
    took = time.time() - t0
    time.sleep(0.03)
    (d / "count.stop").write_text("")  # stop between two complete writes
    p.wait()
    wrote = int(count.read_text() or 0)
    jj(b, "st", ok=False)
    text = target.read_text()
    here = {l for l in text.splitlines() if l.startswith("w")}
    missing = [n for n in range(1, wrote + 1) if f"w{n}" not in here]
    # A line that is gone from disk may still be in some commit jj kept.
    kept = set()
    if missing:
        for c in rev(b, "all()"):
            kept |= set(jj(b, "file", "show", "--ignore-working-copy", "-r", c, "shared.txt", ok=False).splitlines())
    gone = [n for n in missing if f"w{n}" not in kept]
    if how == "swap" and missing:
        # The file that was swapped out waits in the copy. Late writes are in it.
        for x in ("shared.txt", "shared.txt.tmp"):
            if (d / "copy" / x).exists():
                kept |= set((d / "copy" / x).read_text().splitlines())
        gone = [n for n in missing if f"w{n}" not in kept]
    guarded = set((guard / "shared.txt").read_text().splitlines())
    beyond = [n for n in gone if f"w{n}" not in guarded]
    replaced = writer != "append" or (b / "f1.txt").stat().st_ino != probe_inode
    return dict(wrote=wrote, off_disk=len(missing), in_no_commit=len(gone), beyond_guard=len(beyond), replaced=replaced, skipped="skipped" in out, ms=round(took * 1000),
                parent_change=("line 40 from parent" in text) if same_file else None)


def stale(i, method):
    """A, B, C: moving B makes C stale while C holds unsaved edits of many kinds."""
    d = ROOT / f"stale-{method}-{i}"
    d.mkdir()
    jj(d, "git", "init", "p")
    p = d / "p"
    (p / ".gitignore").write_text(".env\n")
    (p / "t0").write_text("t0\n")
    jj(p, "commit", "-m", "T0")
    prev = p
    ws, ids = {}, {}
    for n in "ABC":
        jj(prev, "workspace", "add", "-r", "@-", f"../{n}")
        w = d / n
        for k in ("edit", "del", "ren", "bin"):
            (w / f"{n}.{k}").write_bytes(f"{n} {k}\n".encode() * 5)
        jj(w, "commit", "-m", n.lower())
        ws[n], ids[n], prev = w, rev(w, "@-")[0], w
    (ws["A"] / "A2").write_text("x\n")
    # The new base also adds files whose names C uses for files jj does not save.
    (ws["A"] / "big.bin").write_text("parent\n")
    jj(ws["A"], "commit", "-m", "a2")
    c = ws["C"]
    (c / "C.edit").write_text("edited by C\n")
    (c / "A.edit").write_text("C edits a file that A owns\n")
    (c / "new.txt").write_text("new\n")
    (c / "C.del").unlink()
    os.rename(c / "C.ren", c / "C.renamed")
    (c / "C.bin").write_bytes(bytes(range(256)) * 10)
    (c / ".env").write_text("secret\n")
    (c / "big.bin").write_bytes(b"\0\1" * 1_500_000)
    (c / "run.sh").write_text("#!/bin/sh\n")
    os.chmod(c / "run.sh", 0o755)
    os.symlink("t0", c / "link")

    def picture():
        out = {}
        for f in sorted(c.rglob("*")):
            r = f.relative_to(c)
            if r.parts[0] in (".jj", ".git") or f.is_dir() and not f.is_symlink():
                continue
            out[str(r)] = ("link", os.readlink(f)) if f.is_symlink() else (
                hashlib.sha256(f.read_bytes()).hexdigest(), bool(f.stat().st_mode & 0o100))
        return out

    before = picture()
    jj(ws["B"], "rebase", "-s", ids["B"], "-d", rev(ws["A"], "@-")[0])
    was_stale = "stale" in jj(c, "st", ok=False)
    up = jj(c, "workspace", "update-stale", ok=False)
    mid = picture()
    lost_now = [k for k in before if mid.get(k) != before[k]]
    change = subprocess.run(["jj", "log", "--ignore-working-copy", "--no-graph", "-r", "@", "-T", "change_id"],
                            cwd=c, env=ENV, capture_output=True, text=True).stdout
    clean = rev(c, "@")[0]
    copies = [x for x in rev(c, f"change_id({change}) & ~empty()") if x != clean]
    recovered = False
    edited = {}
    if len(copies) == 1 and method == "edit":
        # Make the copy that holds the edits the working revision.
        jj(c, "edit", copies[0], ok=False)
        edited = picture()
        jj(c, "abandon", clean, ok=False)
        recovered = True
    elif len(copies) == 1:
        # Stay on the clean revision and bring over only the paths that were edited.
        # A rename is two paths, so `--name-only`, which lists one, is not enough.
        paths = [x for x in subprocess.run(["jj", "diff", "--ignore-working-copy", "-r", copies[0], "-T", 'source.path() ++ "\n" ++ target.path() ++ "\n"'], cwd=c, env=ENV,
                                           capture_output=True, text=True).stdout.splitlines() if x]
        jj(c, "restore", "--from", copies[0], *[f'root-file:"{x}"' for x in paths], ok=False)
        edited = picture()
        jj(c, "abandon", copies[0], ok=False)
        recovered = True
    after = picture()
    wrong = [k for k in before if after.get(k) != before[k]]
    # The last step of the plan: put back any file jj does not save.
    big_ok = dict(after_update_stale=mid.get("big.bin") == before["big.bin"],
                  after_edit=recovered and edited.get("big.bin") == before["big.bin"])
    back = [k for k in ("C.del", "C.ren") if k in after]
    return dict(was_stale=was_stale, off_disk_after_update=len(lost_now), copies=len(copies), recovered=recovered,
                wrong=wrong, big=big_ok, deleted_file_came_back=back, has_base="A2" in after, skipped="skipped" in up)


print(subprocess.run(["jj", "--version"], capture_output=True, text=True).stdout.strip())
for how in ("in place", "swap"):
    for same in (False, True):
        for w in WRITERS:
            rs = [race(i, w, same, how) for i in range(RUNS)]
            s = lambda k: sum(r[k] for r in rs)
            print(json.dumps(dict(test="race", move=how, writer=w, base_changes_same_file=same, runs=RUNS, lines_written=s("wrote"),
                                  runs_with_lines_off_disk=sum(r["off_disk"] > 0 for r in rs), lines_off_disk=s("off_disk"),
                                  runs_with_lines_kept_nowhere=sum(r["in_no_commit"] > 0 for r in rs), lines_kept_nowhere=s("in_no_commit"),
                                  lines_not_even_in_guard=s("beyond_guard"), jj_replaces_files=all(r["replaced"] for r in rs),
                                  runs_jj_skipped_a_file=sum(r["skipped"] for r in rs),
                                  runs_missing_parent_change=sum(r["parent_change"] is False for r in rs),
                                  median_move_ms=sorted(r["ms"] for r in rs)[RUNS // 2])), flush=True)
for method in ("edit", "restore"):
    rs = [stale(i, method) for i in range(RUNS)]
    print(json.dumps(dict(test="stale", method=method, runs=RUNS, was_stale=sum(r["was_stale"] for r in rs), recovered=sum(r["recovered"] for r in rs),
                      byte_for_byte=sum(not r["wrong"] and not r["deleted_file_came_back"] for r in rs), has_base=sum(r["has_base"] for r in rs),
                      wrong=sorted({k for r in rs for k in r["wrong"]}), big_file_kept_by=dict(update_stale=sum(r["big"]["after_update_stale"] for r in rs), edit=sum(r["big"]["after_edit"] for r in rs)), came_back=sorted({k for r in rs for k in r["deleted_file_came_back"]}),
                      copies=sorted({r["copies"] for r in rs}), skipped=sum(r["skipped"] for r in rs))))
print("folders left in: <temporary folder>" if os.environ.get("HIDE") else f"folders left in: {ROOT}")
