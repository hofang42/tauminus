# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Verify the standalone idle echo control produced three traceable native samples."""

import json
import re
from collections import Counter
from pathlib import Path
import sys

out = Path(sys.argv[1])
report = json.loads((out / "report.json").read_text())
assert report["diagnostic"] == "quiet-pane-idle-echo"
assert report["visible"] == "visible" and report["focused"]
assert report["grid"]["cols"] > 0 and report["grid"]["rows"] > 0
expected = [f"idle echo control, round {i}" for i in (1, 2, 3)]
assert [row["name"] for row in report["scenarios"]] == expected
notes = {}
for line in (out / "report.json.log").read_text().splitlines():
    if " timing: {" not in line:
        continue
    name, raw = line.split(" ", 1)[1].split(" timing: ", 1)
    assert name not in notes
    notes[name] = json.loads(raw)
assert set(notes) == set(expected)
dispatches = Counter()
calibrations = Counter()
for line in (out / "app.log").read_text(errors="replace").splitlines():
    if "bench echo " not in line:
        continue
    plain = re.sub(r"\x1b\[[0-9;]*m", "", line)
    fields = dict(re.findall(r"\b(channel|index|sequence)=(\d+)", plain))
    if "bench echo dispatch" in plain:
        dispatches[int(fields["channel"]), int(fields["index"])] += 1
    elif "bench echo calibration" in plain:
        calibrations[int(fields["channel"]), int(fields["sequence"])] += 1
for row in report["scenarios"]:
    timing = notes[row["name"]]
    probe = timing["p99Probe"]
    assert row["completed"] and row["latencyMs"]["n"] >= 100
    assert probe["rendered"] and not probe["ambiguous"]
    assert probe["echoMessageIndex"] is not None
    assert timing["clockStart"]["channel"] == timing["clockEnd"]["channel"]
    assert dispatches[timing["clockStart"]["channel"], probe["echoMessageIndex"]] == 1
    for clock in (timing["clockStart"], timing["clockEnd"]):
        assert calibrations[clock["channel"], clock["sequence"]] == 1
    assert abs(row["latencyMs"]["p99"] - probe["latencyMs"]) < 0.001
    print(report["renderer"], row["name"], row["latencyMs"])
