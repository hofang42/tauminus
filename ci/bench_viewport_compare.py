# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Prepare and verify the in-run viewport experiment for issue 231."""
import hashlib
from pathlib import Path
import sys

UPSTREAM = "b336ec65a086c056d4804b3d4c2347da5663d3f23c3f25be866467bd8857ad59"
ENTRY = Path("apps/desktop/node_modules/@xterm/xterm/lib/xterm.mjs")


def prepare(side):
    original = ENTRY.read_bytes()
    assert hashlib.sha256(original).hexdigest() == UPSTREAM
    if side == "reference":
        return
    source = original.decode()
    dims = "withScrollDimensions(t,e){return new s(this._forceIntegerValues"
    pos = "withScrollPosition(t){return new s(this._forceIntegerValues"
    same = lambda key: f"(t.{key}===undefined||t.{key}===this.{key})"
    dimensions = "&&".join(same(key) for key in ("width", "height", "scrollWidth", "scrollHeight"))
    dimensions += "&&(e||(this.scrollLeft===this.rawScrollLeft&&this.scrollTop===this.rawScrollTop))"
    position = "(t.scrollLeft===undefined||t.scrollLeft===this.rawScrollLeft)&&(t.scrollTop===undefined||t.scrollTop===this.rawScrollTop)"
    for pattern, guard in ((dims, dimensions), (pos, position)):
        assert source.count(pattern) == 1, pattern
        source = source.replace(pattern, pattern.replace("{return", "{if(" + guard + ")return this;return"))
    # Replace the CI file atomically to avoid modifying pnpm's hardlinked store.
    temp = ENTRY.with_suffix(".bench-tmp")
    temp.write_bytes(source.encode())
    temp.replace(ENTRY)


def verify_built(side):
    matches = []
    for js in Path("apps/desktop/dist").rglob("*.js"):
        text = js.read_text()
        if "withScrollDimensions(" not in text:
            continue
        import re
        pattern = r"withScrollDimensions\([^()]*\)\{(.{0,1000}?)\}withScrollPosition\([^()]*\)\{(.{0,650}?)\}createScrollEvent\("
        matches.extend(re.findall(pattern, text))
    assert len(matches) == 1, len(matches)
    for body in matches[0]:
        assert ("rawScrollLeft" in body and "rawScrollTop" in body), body
        # The guards introduce strict equality checks against raw (unclamped)
        # positions. The reference's two straight-line constructors have none.
        assert ("===" in body) == (side == "candidate"), body
    print(side, "verified both compiled viewport methods")


if __name__ == "__main__":
    mode, variant = sys.argv[1:]
    assert variant in ("reference", "candidate")
    {"prepare": prepare, "verify": verify_built}[mode](variant)
