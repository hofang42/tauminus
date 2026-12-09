# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Instrument exactly the pinned xterm ESM consumed by Vite. Never edit pnpm hardlinks."""
from pathlib import Path
import hashlib
entry=Path("apps/desktop/node_modules/@xterm/xterm/lib/xterm.mjs")
src=entry.read_text(encoding="utf8")
assert hashlib.sha256(src.encode()).hexdigest()=="b336ec65a086c056d4804b3d4c2347da5663d3f23c3f25be866467bd8857ad59"
def edit(s,rep):
    global src
    assert src.count(s)==1,s
    src=src.replace(s,rep)
def prefix(site): return f"globalThis.tauminusAllocCount&&globalThis.tauminusAllocCount.{site}++,"
edit("r.lines.recycle().copyFrom(n)","("+prefix("recycle")+"r.lines.recycle().copyFrom(n))")
edit("r.lines.push(n.clone())","("+prefix("clone")+"r.lines.push(n.clone()))")
edit("withScrollDimensions(t,e){return new s(this._forceIntegerValues","withScrollDimensions(t,e){return "+prefix("dimState")+"new s(this._forceIntegerValues")
edit("withScrollPosition(t){return new s(this._forceIntegerValues","withScrollPosition(t){return "+prefix("posState")+"new s(this._forceIntegerValues")
edit("this._scrollableElement.setScrollDimensions({height:this._renderService",prefix("dimensionObjects")+"this._scrollableElement.setScrollDimensions({height:this._renderService")
start=src.index('this._scrollableElement.setScrollDimensions({height:this._renderService')
end=src.index("_handleScroll(",start)
piece=src[start:end]
assert piece.count("this._scrollableElement.setScrollPosition({")==1
piece=piece.replace("this._scrollableElement.setScrollPosition({","("+prefix("positionObjects")+"this._scrollableElement).setScrollPosition({")
src=src[:start]+piece+src[end:]
pat=r'this._document.createElement("span")'
assert src.count(pat)>=2
src=src.replace(pat,"("+prefix("domSpan")+pat+")")
tmp=entry.with_suffix(".diag.tmp");tmp.write_bytes(src.encode());tmp.replace(entry)
