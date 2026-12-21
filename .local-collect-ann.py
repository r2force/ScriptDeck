#!/usr/bin/env python3
"""Collect FMTPATCH annotations + failure messages from a run (local tool, not committed)."""
import base64, json, re, subprocess, sys

run = sys.argv[1]
def api(path):
    return json.loads(subprocess.check_output(["gh", "api", path], text=True))

jobs = api(f"repos/r2force/ScriptDeck/actions/runs/{run}/jobs")["jobs"]
for job in jobs:
    jid = job["id"]
    anns = api(f"repos/r2force/ScriptDeck/check-runs/{jid}/annotations?per_page=100")
    parts, total = {}, None
    for a in anns:
        m = re.match(r"FMTPATCH:(\d+):(\d+):(.*)$", a["message"], re.S)
        if m:
            parts[int(m.group(1))] = m.group(3)
            total = int(m.group(2))
    if total and all(i in parts for i in range(1, total + 1)):
        data = base64.b64decode("".join(parts[i] for i in range(1, total + 1)))
        open("fmt.patch", "wb").write(data)
        print(f"[{job['name']}] FMTPATCH ok: {total} chunks, {len(data)} bytes -> fmt.patch")
    for a in anns:
        if a["annotation_level"] == "failure":
            print(f"[{job['name']}] FAILURE: {a['message'][:6000]}")
            print("=====")
