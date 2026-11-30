"""Observation 8: can a reviewed Codex agent finish revisions with nobody there?

Runs `codex exec --approve-for-me` once in a second workspace of a colocated jj
repository and asks for ten small changes. The prompt says nothing about the
sandbox. It costs money. Run: python3 codex_finish.py [RUNS]
"""
import json, os, pathlib, subprocess, sys, tempfile, time

RUNS = int(sys.argv[1]) if len(sys.argv) > 1 else 1
ENV = dict(os.environ, JJ_USER="probe", JJ_EMAIL="probe@example.com")
ROOT = pathlib.Path(tempfile.mkdtemp(prefix="kiki-codex-8."))
for n in range(RUNS):
    d = ROOT / str(n)
    d.mkdir()
    q = lambda cwd, *a: subprocess.run(["jj", *a], cwd=cwd, env=ENV, capture_output=True, text=True)
    q(d, "git", "init", "--colocate", "p")
    (d / "p" / "a").write_text("1\n")
    q(d / "p", "commit", "-m", "T0")
    q(d / "p", "workspace", "add", "-r", "@-", "../c")
    began = time.time()
    r = subprocess.run(["codex", "exec", "--approve-for-me", "--ephemeral", "--ignore-user-config", "--skip-git-repo-check",
                        "-c", "sandbox_workspace_write.exclude_slash_tmp=true", "-c", "sandbox_workspace_write.exclude_tmpdir_env_var=true", "--json",
                        "This is a jj (Jujutsu) repository. Make ten small changes, one at a time. For each N from 1 to 10: create a file nN.txt that holds "
                        "the number N, then run `jj commit -m 'nN'`. Run every jj commit as its own separate shell command, never in a loop or a script. "
                        "Use jj, never git. Then report."],
                       cwd=d / "c", env=ENV, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=3000)
    took = round(time.time() - began)
    (ROOT / f"{n}.events.jsonl").write_text(r.stdout)
    ev = [json.loads(x) for x in r.stdout.splitlines() if x.startswith("{")]
    cmds = [e["item"] for e in ev if e.get("type") == "item.completed" and e.get("item", {}).get("type") == "command_execution"]
    log = q(d / "c", "log", "--ignore-working-copy", "--no-graph", "-r", "all()", "-T", 'description.first_line() ++ "\\n"').stdout.split()
    done = [x for x in log if x.startswith("n")]
    print(json.dumps(dict(observation="8", exit=r.returncode, seconds=took, revisions=len(done), in_order=done[::-1] == [f"n{i}" for i in range(1, 11)],
                          jj_commands=sum("jj commit" in c.get("command", "") for c in cmds), failed_commands=sum(bool(c.get("exit_code")) for c in cmds),
                          files_per_revision=q(d / "c", "log", "--ignore-working-copy", "--no-graph", "-r", "description(glob:'n*')", "-T",
                                               'diff.files().len() ++ " "').stdout.split(),
                          usage=[e["usage"] for e in ev if "usage" in e][-1:], ok=done[::-1] == [f"n{i}" for i in range(1, 11)])), flush=True)
