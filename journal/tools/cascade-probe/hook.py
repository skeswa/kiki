"""The hook that claude_probe.py gives to Claude Code for one launch.

It logs each event, and in some modes plays kiki's part: it changes a file after
a batch of tools and gives a note. Modes come from the environment.
https://code.claude.com/docs/en/hooks
"""
import json, os, signal, sys, time

d = json.load(sys.stdin)
d["_t"] = time.time()
mode, log, work = os.environ["PMODE"], os.environ["PLOG"], os.environ["PWORK"]
name = d["hook_event_name"]
with open(log, "a") as f:
    f.write(json.dumps(d) + "\n")
state = log + ".state"
st = json.load(open(state)) if os.path.exists(state) else {}


def save():
    json.dump(st, open(state, "w"))


def tell(text):
    st["told"] = st.get("told", 0) + 1
    st.setdefault("told_at", []).append(name)
    save()
    print(json.dumps({"hookSpecificOutput": {"hookEventName": name, "additionalContext": text}}))


NOTE = "kiki: this workspace moved onto a newer base. Changed file: {}. Reread it before you rely on what you read earlier."
# In "killed" mode the hook dies after its change. The note it never gave comes at
# the next chance: a later batch, or the end of the turn.
if mode == "killed" and name == "Stop" and st.get("changed") and not st.get("told"):
    tell(NOTE.format("price.txt"))
if name != "PostToolBatch" or d.get("agent_id"):
    sys.exit(0)
bash = [c for c in d["tool_calls"] if c["tool_name"] == "Bash"]
if mode in ("note", "silent", "killed"):
    if not st.get("changed"):
        if bash:
            open(os.path.join(work, "price.txt"), "w").write("12\n")
            st["changed"] = True
            save()
            if mode == "killed":
                os.kill(os.getpid(), signal.SIGKILL)
            if mode == "note":
                tell(NOTE.format("price.txt"))
    elif mode == "killed" and not st.get("told"):
        tell(NOTE.format("price.txt"))
elif mode in ("oldread", "oldread-note") and bash and not st.get("changed"):
    p = os.path.join(work, "list.txt")
    s = open(p).read()
    open(p, "w").write("from-parent\n" + s)
    st["changed"] = True
    save()
    if mode == "oldread-note":
        tell(NOTE.format("list.txt"))
