import json, os, subprocess, sys, tempfile
LEDGER = os.environ["JUDGE_LEDGER"]
BOUND = float(os.environ["JUDGE_BOUND"])
CAP = 0.25
prompt = sys.stdin.read()
spent = 0.0
if os.path.exists(LEDGER):
    spent = sum(float(l.split()[0]) for l in open(LEDGER) if l.strip())
if spent + CAP > BOUND:
    sys.stderr.write("ledger bound reached\n")
    sys.exit(3)
env = {"PATH": os.environ["PATH"], "HOME": os.environ["HOME"]}
tok = os.path.expanduser("~/.config/hephaestium/claude-token")
env["CLAUDE_CODE_OAUTH_TOKEN"] = open(tok).read().strip()
env["CLAUDE_CONFIG_DIR"] = tempfile.mkdtemp()
cwd = tempfile.mkdtemp()
p = subprocess.run(
    ["claude", "-p", "--output-format", "json", "--no-session-persistence",
     "--model", "sonnet", "--tools", "", "--strict-mcp-config",
     "--disable-slash-commands", "--max-budget-usd", str(CAP)],
    input=prompt, capture_output=True, text=True, env=env, cwd=cwd, timeout=170)
try:
    j = json.loads(p.stdout)
except Exception:
    sys.stderr.write("unparseable: %s\n" % p.stderr[:200])
    sys.exit(1)
cost = float(j.get("total_cost_usd") or 0)
with open(LEDGER, "a") as f:
    f.write("%.6f\n" % cost)
if j.get("is_error"):
    sys.exit(1)
print(j.get("result", ""))
