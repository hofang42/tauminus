# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Collect residency for named mappings in benchmark-owned WebContent descendants only."""
from collections import defaultdict
import json
import os
from pathlib import Path
import re
import sys
import time

sys.path.insert(0, str(Path.cwd() / "ci"))
import bench_mixed

header = re.compile(r"^[0-9a-f]+-[0-9a-f]+\s")
tag = re.compile(r"\[anon:tm231-libpas-(\d+)\]$")
metrics = ("Size:", "Rss:", "Anonymous:", "Private_Dirty:", "Swap:")
original = bench_mixed.process_sample
original_running = bench_mixed.running
out = Path(sys.argv[3])
page = os.sysconf("SC_PAGE_SIZE")

def parse(lines):
    regions = defaultdict(lambda: [0] * len(metrics))
    current = None
    for line in lines:
        if header.match(line):
            found = tag.search(line.rstrip())
            current = regions[int(found[1])] if found else None
        elif current is not None:
            parts = line.split()
            if parts and parts[0] in metrics:
                current[metrics.index(parts[0])] += int(parts[1])
    return dict(regions)

def sample(pid):
    groups = original(pid)
    before = round(time.time()*1000)
    content = {}
    ids = ",".join(f"{p}/{birth}" for p,birth in sorted(groups[1]))
    for (p,birth), (_,rss,name) in groups[1].items():
        if not name.startswith("WebKitWebProces"):
            continue
        try:
            with Path(f"/proc/{p}/smaps").open() as stream:
                regions = parse(stream)
        except (FileNotFoundError, ProcessLookupError):
            continue
        content[f"{p}/{birth}"] = {"rssKiB":rss, "regions":regions}
    row = {"begin":before, "end":round(time.time()*1000), "ids":ids,
           "webRssKiB":bench_mixed.rss_kib(groups[1]), "basePageBytes":page, "content":content}
    with (out / "libpas.jsonl").open("a") as dest:
        dest.write(json.dumps(row,separators=(",",":"))+"\n")
    return groups

def running(command, log, **kwargs):
    env = kwargs.get("env")
    library = os.environ.get("TAUMINUS_DIAG_LIBRARY")
    if library and env and env.get("TAUMINUS_BENCH_OUT"):
        kwargs["env"] = {**env, "LD_PRELOAD": library}
    return original_running(command, log, **kwargs)

bench_mixed.running = running
bench_mixed.process_sample = sample
raise SystemExit(bench_mixed.main())
