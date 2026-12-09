# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Separate the background from the real rounded pane border in the candidate only."""
from pathlib import Path
import sys

root = Path("apps/desktop/src/features/workspace/PaneTree.tsx")
text = root.read_text(encoding="utf8")
token = '        "relative h-full w-full overflow-hidden rounded-[var(--tm-radius)] border bg-terminal",'
assert text.count(token) == 1
if sys.argv[1] == "candidate":
    begin = text.index("    <div\n      ref={container}")
    end = text.index("    </div>\n  );", begin) + len("    </div>")
    section = text[begin:end].replace(" border bg-terminal", " border")
    wrapper = '    <div className="h-full w-full rounded-[var(--tm-radius)] bg-terminal">\n'
    wrapped = wrapper + "\n".join("  " + line for line in section.splitlines()) + "\n    </div>"
    root.write_bytes((text[:begin] + wrapped + text[end:]).encode())
elif sys.argv[1] == "reference":
    runner = Path("ci/bench_mixed.py")
    src = runner.read_text(encoding="utf8")
    anchor = '    for name in ("SSH_AUTH_SOCK",'
    assert src.count(anchor) == 1
    runner.write_bytes(src.replace(anchor, '    if library := os.environ.get("TAUMINUS_DIAG_LIBRARY"):\n        env["LD_PRELOAD"] = library\n'+anchor).encode())
else:
    raise ValueError(sys.argv[1])
