# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Join the renderer's marked edit to its Chrome animation frame and presentation ID."""
from collections import defaultdict
import gzip
import json
from pathlib import Path
import re
import sys


def union_us(parts, left, right):
    total, last = 0, left
    for start, stop in sorted(parts):
        if stop <= last or start >= right:
            continue
        total += max(0, min(stop, right) - max(start, last))
        last = max(last, stop)
    return total


def analyze(trace, count=100):
    events = trace["traceEvents"]
    marks = defaultdict(dict)
    renderer = set()
    for event in events:
        match = re.fullmatch(r"native224/(\d+)/(input|return-match|return-pending|raf-match|raf-pending|expected|after)", event["name"])
        if not match or event["ph"] not in ("I", "i", "R"):
            continue
        index, phase = int(match[1]), match[2]
        if phase in marks[index]:
            raise ValueError(f"Duplicate marker {index}/{phase}")
        marks[index][phase] = event["ts"]
        renderer.add((event["pid"], event["tid"]))
    if len(renderer) != 1 or set(marks) != set(range(count)):
        raise ValueError(f"Expected one renderer and {count} edits, found {len(renderer)} and {len(marks)}")
    pid, tid = renderer.pop()
    main = sorted((e for e in events if e["pid"] == pid and e["tid"] == tid), key=lambda e: e["ts"])
    pipeline = defaultdict(list)
    for event in events:
        if event["pid"] == pid and event["ph"] == "b" and event["name"] == "PipelineReporter":
            fields = event.get("args", {}).get("frame_reporter", {})
            if "frame_sequence" in fields and "frame_source" in fields:
                pipeline[fields["frame_source"], fields["frame_sequence"]].append(fields.get("state"))
    frames, active, presented = [], {}, defaultdict(list)
    intervals = defaultdict(list)
    functions = defaultdict(list)
    for event in main:
        name, phase, ts = event["name"], event["ph"], event["ts"]
        args = event.get("args", {})
        token = str(event.get("id2", {}).get("local"))
        if name == "AnimationFrame" and phase == "b":
            active[token] = event
        elif name == "AnimationFrame" and phase == "e" and token in active:
            begin = active.pop(token)
            frames.append((begin["ts"], ts, begin["args"]))
        elif name == "AnimationFrame::Presentation" and phase == "n" and "id" in args:
            presented[args["id"]].append(ts)
        elif phase == "X" and event.get("dur", 0) > 0:
            if name == "FunctionCall":
                data = args.get("data", {})
                location = (data.get("url", ""), data.get("lineNumber", 0), data.get("columnNumber", 0))
                functions[location].append((ts, ts + event["dur"]))
            if name in ("RunTask", "FunctionCall", "UpdateLayoutTree", "Layout", "PrePaint", "Paint", "Layerize", "Commit", "FireAnimationFrame", "TimerFire", "ProxyMain::BeginMainFrame"):
                intervals[name].append((ts, ts + event["dur"]))
    result = []
    previous_end = -1
    for i in range(count):
        m = marks[i]
        raf_phase = [key for key in m if key.startswith("raf-")]
        return_phase = [key for key in m if key.startswith("return-")]
        if len(m) != 5 or len(raf_phase) != 1 or len(return_phase) != 1:
            raise ValueError(f"Incomplete markers for edit {i}: {list(m)}")
        start, dispatch, raf, expected, end = (m[k] for k in ("input", return_phase[0], raf_phase[0], "expected", "after"))
        if not (previous_end < start <= dispatch <= raf <= expected <= end):
            raise ValueError(f"Unordered markers for edit {i}")
        previous_end = end
        same_frame = [frame for frame in frames if frame[0] <= expected <= frame[1]]
        info = same_frame[0][2] if len(same_frame) == 1 else {}
        token = info.get("id")
        ids = info.get("animation_frame_timing_info", {}).get("begin_frame_id", {})
        presentations = [t for t in presented.get(token, []) if t >= expected]
        ms = lambda t: round(t / 1000, 3)
        result.append({
            "index": i, "returnMatched": return_phase[0] == "return-match", "rafMatched": raf_phase[0] == "raf-match",
            "inputUs": start, "dispatchMs": ms(dispatch - start), "firstRafMs": ms(raf - start),
            "expectedMs": ms(expected - start), "postRafMs": ms(end - raf), "afterMs": ms(end - start),
            "animationId": token, "beginFrameId": ids,
            "presentationMs": ms(presentations[0] - start) if len(presentations) == 1 else None,
            "pipelineStates": pipeline.get((ids.get("source_id"), ids.get("sequence_number")), []),
            "postRafMainMs": {name: ms(union_us(parts, raf, end)) for name, parts in intervals.items()},
            "postRafFunctions": [
                {"url": location[0], "line": location[1], "column": location[2], "durationMs": ms(duration)}
                for location, parts in functions.items() if (duration := union_us(parts, raf, end))
            ],
            "preRafTaskMs": ms(union_us(intervals["RunTask"], start, raf)),
        })
    rank = sorted(result, key=lambda item: item["afterMs"])[(95 * count + 99) // 100 - 1]
    coverage = {
        "rendererFrame": sum(row["animationId"] is not None for row in result),
        "presentation": sum(row["presentationMs"] is not None for row in result),
        "compositor": sum(bool(row["pipelineStates"]) for row in result),
    }
    return {"renderer": [pid, tid], "coverage": coverage, "rank95": rank, "edits": result}


if __name__ == "__main__":
    directory = Path(sys.argv[1])
    with gzip.open(directory / "native-editor-trace.json.gz", "rt", encoding="utf8") as stream:
        data = analyze(json.load(stream))
    (directory / "native-editor-frames.json").write_text(json.dumps(data, indent=2), encoding="utf8")
    print(json.dumps({"coverage": data["coverage"], "rank95": data["rank95"]}, indent=2))
    if not data["coverage"]["presentation"] and not data["coverage"]["compositor"]:
        raise SystemExit("No positively matched presentation or compositor IDs")
