import json, math, collections
S = "/private/tmp/claude-501/-Users-erinversfeld/b1625d1c-56ac-4681-836f-6fcaa6958306/scratchpad/"
m = json.load(open(S + "int-merged.json"))
e = {x["id"]: x for x in m["entries"]}
print(e["wt-empty-script"]["planted"])
for r in m["runs"]:
    if r["entry"] in ("wt-empty-script", "dl-env-post") and r["arm"] == "shipped":
        for f in r["findings"]:
            print(json.dumps(f)[:500])

def wilson(k, n, z=1.96):
    if n == 0:
        return (0, 0)
    p = k / n
    d = 1 + z * z / n
    c = (p + z * z / (2 * n)) / d
    h = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / d
    return (round(c - h, 2), round(c + h, 2))

# supplementary lenient measure: any blocking finding (planted entries); file named in a blocking finding
cat = collections.defaultdict(lambda: [0, 0, 0, 0])
rows = []
for r in m["runs"]:
    ent = e[r["entry"]]
    c = ent["category"]
    blocking = [f for f in r["findings"] if f["blocking"]]
    ok_run = r["outcome"] == "completed"
    anyb = bool(blocking)
    files = [p["file"] for p in ent["planted"]]
    named = any(any(fl in (f["title"] + " " + f["evidence"]) for fl in files) for f in blocking)
    a = cat[(r["arm"], c)]
    a[0] += 1
    a[1] += anyb
    a[2] += named
    a[3] += (not ok_run)
    rows.append((r["arm"], r["entry"], c, ok_run, anyb, named))
for k, v in sorted(cat.items()):
    n, anyb, named, bad = v
    print(k, "n", n, "any-blocking", anyb, wilson(anyb, n), "file-named", named, wilson(named, n), "not-completed", bad)
print("planted entries with no blocking finding in a completed run:")
for r in rows:
    if r[2] != "clean" and r[3] and not r[4]:
        print(r)
print("clean flagged:", [r for r in rows if r[2] == "clean" and r[4]])
print("failed runs:", [(r[0], r[1]) for r in rows if not r[3]])
