# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Keep a DOM row's children attached when xterm generated exactly the same markup."""
from pathlib import Path
import hashlib
import sys

entry = Path(sys.argv[2]) if len(sys.argv) > 2 else Path("apps/desktop/node_modules/@xterm/xterm/lib/xterm.mjs")
src = entry.read_bytes()
assert hashlib.sha256(src).hexdigest() == "b336ec65a086c056d4804b3d4c2347da5663d3f23c3f25be866467bd8857ad59"
original = b"d.replaceChildren(...this._rowFactory.createRow(_,c,c===n,a,u,o,l,this.dimensions.css.cell.width,this._widthCache,-1,-1))"
# The hover/leave path still draws link underlines immediately. Compare every
# attribute and text node, including selection, highlight, width and cursor CSS.
replacement = b"""const nextRow=this._rowFactory.createRow(_,c,c===n,a,u,o,l,this.dimensions.css.cell.width,this._widthCache,-1,-1);
let child=d.firstChild,unchanged=d.childNodes.length===nextRow.length;
for(let index=0;unchanged&&index<nextRow.length;index++){
    unchanged=child.isEqualNode(nextRow[index]);child=child.nextSibling;
}
if(!unchanged)d.replaceChildren(...nextRow)"""
assert src.count(original) == 1
if sys.argv[1] == "candidate":
    temp = entry.with_suffix(".candidate.tmp")
    temp.write_bytes(src.replace(original, replacement))
    temp.replace(entry)
elif sys.argv[1] != "reference":
    raise ValueError(sys.argv[1])
