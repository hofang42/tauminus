# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Use the standard mixed-load gate and retain process-level CPU and RSS evidence."""
import json
from pathlib import Path
import sys
import time

# The job copies this diagnostic next to a temporary experiment manifest. Load
# the unchanged measurement and workload from the checked-out base revision.
sys.path.insert(0, str(Path.cwd() / "ci"))
import bench_mixed

original_sample = bench_mixed.process_sample
destination = Path(sys.argv[3]) / "process-resources.jsonl"


def sample(root):
    groups = original_sample(root)
    now = round(time.time() * 1000)
    records = []
    for group in groups:
        for (pid, created), (ticks, rss, name) in group.items():
            try:
                status = Path(f"/proc/{pid}/status").read_text()
            except (FileNotFoundError, ProcessLookupError, PermissionError):
                continue
            parts = {line.split(":")[0]: int(line.split()[1]) for line in status.splitlines()
                     if line.startswith(("RssAnon:", "RssFile:", "RssShmem:"))}
            records.append({"pid": pid, "created": created, "name": name, "ticks": ticks,
                            "rssKiB": rss, **parts})
    with destination.open("a") as out:
        out.write(json.dumps({"time": now, "processes": records}) + "\n")
    return groups


if __name__ == "__main__":
    bench_mixed.process_sample = sample
    raise SystemExit(bench_mixed.main())
