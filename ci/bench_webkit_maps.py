# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Sample WebKit mappings and correlate completed JSC GC log records with native RSS."""
from collections import defaultdict
import json
from pathlib import Path
import re
import sys
import time
sys.path.insert(0, str(Path.cwd() / "ci"))
import bench_mixed

original = bench_mixed.process_sample
out = Path(sys.argv[3])
mapping = re.compile(r"^[0-9a-f]+-[0-9a-f]+\s+(\S+)\s+\S+\s+\S+\s+\d+\s*(.*)$")
pages = {"Rss:", "Pss:", "Anonymous:", "Private_Dirty:"}

def maps(pid):
    totals = defaultdict(lambda: [0, 0, 0, 0])
    addr = ""
    with Path(f"/proc/{pid}/smaps").open() as source:
        for line in source:
            m = mapping.match(line)
            if m:
                flags, name = m.groups()
                # Aggregate ordinary file translations, retain the allocator's named VMA classes.
                if not name:
                    name = "[anonymous]"
                elif "/" in name and not name.startswith("["):
                    name = "[mapped file]"
                addr = flags + " " + name
            else:
                key = line.partition(" ")[0]
                if key in pages:
                    totals[addr][("Rss:","Pss:","Anonymous:","Private_Dirty:").index(key)] += int(line.split()[1])
    return dict(totals)

def sample(root):
    groups = original(root)
    before = round(time.time() * 1000)
    current = {}
    for (pid, start), (ticks, rss, name) in groups[1].items():
        try: table = maps(pid)
        except (FileNotFoundError, ProcessLookupError): continue
        current[str(pid)] = {"started":start,"name":name,"ticks":ticks,"rssKiB":rss,"vmasKiB":table}
    log_size=(out/"mixed-app.log").stat().st_size
    with (out/"webkit-maps.jsonl").open("a") as dst:
        dst.write(json.dumps({"start":before,"end":round(time.time()*1000),"logBytes":log_size,"procs":current})+"\n")
    return groups

bench_mixed.process_sample=sample
raise SystemExit(bench_mixed.main())
