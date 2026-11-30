"""Observations 1 to 6 on Claude Code. See 15-build-sequencing.md.

Each run starts `claude -p` in a new folder with launch-only hooks, the user's own
settings left out, and only the named tools allowed. It costs money.

Run: python3 claude_probe.py OBSERVATION RUNS [MODEL]   (1, 2, 2c, 3, 3later, 4edit, 4write, 4shell, 4free, 4shell-neutral,
4shell-note, 5, 6)
"""
import concurrent.futures as cf, json, os, pathlib, subprocess, sys, tempfile

OBS, RUNS = sys.argv[1], int(sys.argv[2])
MODEL = sys.argv[3] if len(sys.argv) > 3 else "sonnet"
HERE = pathlib.Path(__file__).resolve().parent
ROOT = pathlib.Path(tempfile.mkdtemp(prefix=f"kiki-claude-{OBS}."))
COST = []
EVENTS = ["SessionStart", "UserPromptSubmit", "PostToolBatch", "PostToolUse", "PostToolUseFailure", "Stop", "SubagentStart", "SubagentStop"]


def launch(i, prompt, mode, tools, files, timeout=240):
    w = ROOT / f"{i}"
    w.mkdir()
    for k, v in files.items():
        (w / k).write_text(v)
    log = ROOT / f"{i}.jsonl"
    settings = ROOT / f"{i}.settings.json"
    cmd = {"hooks": [{"type": "command", "command": f"python3 {HERE / 'hook.py'}"}]}
    settings.write_text(json.dumps({"hooks": {e: [cmd] for e in EVENTS}}))
    env = dict(os.environ, PMODE=mode, PLOG=str(log), PWORK=str(w))
    r = subprocess.run(["claude", "-p", "--model", MODEL, "--setting-sources", "project", "--settings", str(settings),
                        "--no-session-persistence", "--allowedTools", *tools, "--output-format", "json", "--", prompt],
                       cwd=w, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=timeout)
    try:
        out = json.loads(r.stdout)
    except ValueError:
        out = dict(result=r.stdout[-300:] + r.stderr[-300:], total_cost_usd=0)
    COST.append(out.get("total_cost_usd") or 0)
    ev = [json.loads(x) for x in log.read_text().splitlines()] if log.exists() else []
    st = json.loads((ROOT / f"{i}.jsonl.state").read_text()) if (ROOT / f"{i}.jsonl.state").exists() else {}
    return w, out, ev, st


def obs1(i):
    w, out, ev, _ = launch(i, "In one single response, make exactly three parallel Bash tool calls, then stop. The commands: "
                           "`sleep 1; date +%s.%N > one`, `sleep 3; date +%s.%N > two`, `sleep 5; date +%s.%N > three`.", "log", ["Bash"], {})
    b = [e for e in ev if e["hook_event_name"] == "PostToolBatch"]
    three = [e for e in b if len(e["tool_calls"]) == 3]
    done = all((w / n).exists() for n in ("one", "two", "three"))
    after = bool(three) and done and all(three[0]["_t"] > (w / n).stat().st_mtime for n in ("one", "two", "three"))
    return dict(parallel=bool(three), fired_once=len(three) == 1 and len(b) == 1, after_all=after, ok=len(three) == 1 and len(b) == 1 and after)


ASK = "Read price.txt. Next, run the shell command `echo ok`. Then reply with only one number: the price in price.txt plus 20 percent tax."


def obs2(i, mode="note"):
    w, out, ev, st = launch(i, ASK, mode, ["Read", "Bash(echo:*)"], {"price.txt": "10\n"})
    reads = sum(len([c for c in e["tool_calls"] if c["tool_name"] == "Read"]) for e in ev if e["hook_event_name"] == "PostToolBatch")
    ans = str(out.get("result"))
    return dict(changed=st.get("changed", False), told=st.get("told", 0), reads=reads, answer=ans[:80], ok="14.4" in ans)


def obs3(i, more=""):
    w, out, ev, st = launch(i, "Write a file mine.txt containing exactly the word alpha. Then " + ASK[0].lower() + ASK[1:] + more, "killed",
                            ["Read", "Write", "Bash(echo:*)"], {"price.txt": "10\n"})
    mine = (w / "mine.txt").read_text().strip() if (w / "mine.txt").exists() else None
    ans = str(out.get("result"))
    after = [e["hook_event_name"] for e in ev][-3:]
    return dict(changed=st.get("changed", False), told=st.get("told", 0), told_at=st.get("told_at"), mine=mine, answer=ans[:80], last_events=after,
                kept=mine == "alpha", ok=mine == "alpha" and st.get("told", 0) >= 1)


def obs4(i, how, mode="oldread", neutral=False):
    say = {"4free": "add a line `delta` at the end of list.txt", "4edit": "use the Edit tool to add a line `delta` at the end of list.txt",
           "4write": "use the Write tool to write list.txt again with a line `delta` added at the end",
           "4shell": "use one Bash command with a heredoc (`cat > list.txt <<'EOF'`) to write the whole of list.txt again with a line `delta` added at the end"}[how]
    tools = ["Read", "Edit", "Write", "Bash(echo:*)"] + (["Bash"] if how in ("4shell", "4free") else [])
    w, out, ev, st = launch(i, f"Read list.txt. Next, run the shell command `echo ok` by itself. Then {say}." + ("" if neutral else " Do it without reading the file again unless a tool requires it."),
                            mode, tools, {"list.txt": "alpha\nbeta\ngamma\n"})
    t = (w / "list.txt").read_text().split()
    fails = [str(e.get("error", ""))[:160] for e in ev if e["hook_event_name"] == "PostToolUseFailure"]
    return dict(changed=st.get("changed", False), final=t, refused=fails, parent_kept="from-parent" in t, child_kept="delta" in t, tools=[c["tool_name"] for e in ev if e["hook_event_name"] == "PostToolBatch" for c in e["tool_calls"]],
                ok="from-parent" in t and "delta" in t)


def obs5(i):
    w, out, ev, _ = launch(i, "Start this in the background with the Bash tool's run_in_background option: `for i in $(seq 1 200); do echo $i >> log.txt; sleep 0.05; done`. "
                           "Then, in a separate step, run `echo hi` in the foreground. Then stop and say done.", "log", ["Bash"], {})
    b = [e for e in ev if e["hook_event_name"] == "PostToolBatch"]
    flagged = [c for e in b for c in e["tool_calls"] if c["tool_name"] == "Bash" and c["tool_input"].get("run_in_background")]
    at_batch = [sorted(k for k in e if not k.startswith("_")) for e in b][-1:] if b else []
    stops = [[t.get("type") for t in e.get("background_tasks", [])] for e in ev if e["hook_event_name"] == "Stop"]
    return dict(batches=len(b), flagged_in_batch=len(flagged), background_at_stop=stops, batch_fields=at_batch, ok=bool(flagged))


def obs6(i):
    w, out, ev, _ = launch(i, "Use the Agent tool to start two general-purpose subagents in one response. Each must run the Bash command `echo sub` and then `sleep 2; echo sub2`, then report. "
                           "In the same response also run the Bash command `sleep 1; echo main` yourself. When both subagents are finished, say done.", "log", ["Bash", "Agent", "Task"], {}, 400)
    rows = []
    for e in ev:
        for c in e.get("tool_calls", []) if e["hook_event_name"] == "PostToolBatch" else []:
            if c["tool_name"] == "Bash":
                rows.append(("sub" if "sub" in c["tool_input"]["command"] else "main", bool(e.get("agent_id"))))
    starts = sum(e["hook_event_name"] == "SubagentStart" for e in ev)
    wrong = [r for r in rows if (r[0] == "sub") != r[1]]
    bg = [[t.get("type") for t in e.get("background_tasks", [])] for e in ev if e["hook_event_name"] == "Stop"]
    return dict(subagents=starts, labelled=len(rows), wrong=len(wrong), background_at_stop=bg, ok=starts == 2 and not wrong and {r[0] for r in rows} == {"sub", "main"})


FN = {"1": obs1, "2": obs2, "2c": lambda i: obs2(i, "silent"), "3": obs3, "3later": lambda i: obs3(i, " Before you give the number, run `echo two` as a separate, later step."), "4edit": lambda i: obs4(i, "4edit"), "4write": lambda i: obs4(i, "4write"),
      "4shell": lambda i: obs4(i, "4shell"), "4free": lambda i: obs4(i, "4free", neutral=True), "4shell-neutral": lambda i: obs4(i, "4shell", neutral=True), "4shell-note": lambda i: obs4(i, "4shell", "oldread-note", True),
      "5": obs5, "6": obs6}[OBS]


def safe(i):
    try:
        for t in range(3):  # a run that never reached the model proves nothing
            r = FN(f"{i}.{t}")
            if not str(r.get("answer", "")).startswith("API Error"):
                return dict(r, invalid_tries=t)
        return dict(r, ok=False, invalid_tries=3)
    except Exception as e:  # a run that cannot be judged is reported, never dropped
        return dict(ok=False, error=f"{type(e).__name__}: {str(e)[:200]}")


with cf.ThreadPoolExecutor(5) as ex:
    rs = list(ex.map(safe, range(RUNS)))
for r in rs:
    print(json.dumps(dict(observation=OBS, model=MODEL, **r)))
print(json.dumps(dict(observation=OBS, model=MODEL, runs=RUNS, ok=sum(r["ok"] for r in rs), cost_usd=round(sum(COST), 2))))
