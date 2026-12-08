# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Build the #231 row backing experiment against the pinned xterm distribution."""
import hashlib
from pathlib import Path
import sys

ENTRY = Path("apps/desktop/node_modules/@xterm/xterm/lib/xterm.mjs")
DIGEST = "b336ec65a086c056d4804b3d4c2347da5663d3f23c3f25be866467bd8857ad59"

def once(source, old, new):
    assert source.count(old) == 1, old
    return source.replace(old, new)

def candidate(source):
    # Only ordinary history growth uses pooled slabs. Mark clones with their exclusive slot size.
    source = once(source, "clone(){let t=new s(0);t._data=new Uint32Array(this._data),t.length=this.length;",
                  "clone(backing){let t=new s(0);if(backing){t._data=backing;backing.set(this._data);t._slotBytes=backing.byteLength;}else{t._data=new Uint32Array(this._data);}t.length=this.length;")
    start = source.index("resize(t,e){if(t===this.length)return this._data.length")
    end = source.index("fill(t,e=!1){", start)
    resize = source[start:end]
    assert resize.count("this._data.buffer.byteLength") == 4
    resize = resize.replace("this._data.buffer.byteLength", "(this._slotBytes||this._data.buffer.byteLength)")
    resize = once(resize, "new Uint32Array(this._data.buffer,0,i)", "new Uint32Array(this._data.buffer,this._data.byteOffset,i)")
    resize = once(resize, "r.set(this._data),this._data=r", "r.set(this._data),this._data=r,this._slotBytes=0")
    resize = once(resize, "t.set(this._data),this._data=t,1", "t.set(this._data),this._data=t,this._slotBytes=0,1")
    source = source[:start]+resize+source[end:]
    source = once(source, "this.length!==t.length?this._data=new Uint32Array(t._data):this._data.set(t._data)",
                  "this.length!==t.length?(this._data=new Uint32Array(t._data),this._slotBytes=0):this._data.set(t._data)")
    source = once(source, "r.lines.push(n.clone())", "r.lines.push(this._cloneHistoryRow(n))")
    # Each pane's current slab is bounded to 16 KiB. Oversized rows use the upstream path.
    # The last slab lives with the pane. Each row owns a disjoint view even after a resize.
    marker = "scrollLines("
    site = source.index("r.lines.push(this._cloneHistoryRow(n))")
    i = source.index(marker, site)
    method = """_cloneHistoryRow(line){
        const cells=line.length*3;
        if(cells<=0||cells>4096)return line.clone();
        if(!this._historyCells || this._historyAt+cells>this._historyCells.length){
            this._historyCells=new Uint32Array(Math.floor(4096/cells)*cells);
            this._historyAt=0;
        }
        const offset=this._historyAt;
        this._historyAt+=cells;
        return line.clone(this._historyCells.subarray(offset,offset+cells));
    }"""
    assert source[i-1]=="}"
    return source[:i]+method+source[i:]

def main():
    src = Path(sys.argv[2]) if len(sys.argv)>2 else ENTRY
    data = src.read_bytes()
    assert hashlib.sha256(data).hexdigest() == DIGEST
    if sys.argv[1]=="candidate":
        dest = Path(sys.argv[3]) if len(sys.argv)>3 else src
        temp = dest.with_suffix(".slab-tmp")
        temp.write_bytes(candidate(data.decode()).encode())
        temp.replace(dest)
    else:
        assert sys.argv[1]=="reference"
if __name__=="__main__": main()
