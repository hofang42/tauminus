"""Compare native diagnostics when existing warnings stop the release lint command."""
from collections import Counter
import json
import os
from pathlib import Path
import subprocess
import sys

root = Path("product").resolve()


def collect(revision, expected):
    subprocess.run(["git", "checkout", "--detach", revision], cwd=root, check=True)
    actual = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()
    if actual != expected:
        raise RuntimeError(f"unexpected checkout {actual} for {revision}")
    print(f"Checking {actual}", flush=True)
    command = ["cargo", "clippy", "-p", "tauminus-desktop", "--all-targets", "--locked",
               "--keep-going", "--message-format=json", "--", "-D", "warnings"]
    run = subprocess.Popen(command, cwd=root, stdout=subprocess.PIPE, text=True, encoding="utf-8",
                           errors="replace", env={**os.environ, "RUSTFLAGS": "--cap-lints=warn"})
    diagnostics = Counter()
    desktop = set()
    for line in run.stdout:
        event = json.loads(line)
        if event["reason"] == "compiler-artifact" and "tauminus-desktop" in event["package_id"]:
            target = event["target"]
            desktop.add((target["name"], ",".join(target["kind"]), event["profile"]["test"]))
        if event["reason"] != "compiler-message":
            continue
        message = event["message"]
        if message["level"] not in ("warning", "error"):
            continue
        code = (message.get("code") or {}).get("code", "")
        spans = [span for span in message["spans"] if span["is_primary"]]
        for span in spans:
            path = span["file_name"].replace(chr(92), "/")
            source = tuple(row["text"].strip() for row in span["text"])
            key = (path, code, message["message"], source)
            diagnostics[key] += 1
            if message["level"] == "error" or "/agents/chat" in path:
                print(f"{message['level']} {path}:{span['line_start']} {message['message']}")
        if not spans and message["level"] == "error":
            print(message["message"])
    status = run.wait()
    print(f"Revision {actual}, exit={status}, diagnostics={sum(diagnostics.values())}, "
          f"desktop artifacts={sorted(desktop)}", flush=True)
    return diagnostics, status == 0 and bool(desktop)


baseline, base_compiled = collect("refs/verify/base", os.environ["BASE"])
candidate, candidate_compiled = collect("refs/verify/candidate", os.environ["HEAD"])
extra = candidate - baseline
for (path, code, description, source), count in sorted(extra.items()):
    print(f"ADDED {count}x {path} [{code}] {description} | {' '.join(source)}")
print(f"Extra diagnostics={sum(extra.values())}, removed={sum((baseline-candidate).values())}")
sys.exit(0 if base_compiled and candidate_compiled and not extra else 1)
