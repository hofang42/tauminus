// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later
import assert from "node:assert/strict";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";
const {Terminal}=await import(pathToFileURL(resolve(process.argv[2])).href);
const variant=process.argv[3];
const terms=Array.from({length:3},()=>new Terminal({cols:42,rows:18,scrollback:10000,allowProposedApi:true}));
const lines=Array.from({length:11200},(_,i)=>i%5===0?"\x1b[4;31mhi\x1b[0m "+i:"row "+i);
const text=lines.join("\r\n")+"\r\n";
const data=new TextEncoder().encode(text);
const expected=lines.slice(-10017).map(s=>s.replace(/\x1b\[[0-9;]*m/g,"")).concat("");
for(const term of terms){
    const input=term._core._inputHandler;
    for(let i=0;i<data.length;i+=1024)input.parse(data.subarray(i,i+1024));
    const buf=term._core._bufferService.buffer;
    const rows=Array.from({length:buf.lines.length},(_,i)=>buf.lines.get(i));
    assert.deepEqual(rows.map(l=>l.translateToString(true)),expected);
    const stores=new Set(rows.map(l=>l._data.buffer));
    if(variant==="candidate")assert(stores.size<500,stores.size);
    else assert.equal(stores.size,rows.length);
    const idx=rows.findIndex((v,i)=>i>0 && i<rows.length-2 && (variant==="reference"||v._data.byteOffset>0));
    assert(idx>0);
    const row=rows[idx], l=rows[idx-1], r=rows[idx+1], cell=row.loadCell(0,buf.getNullCell());
    const before=Uint32Array.from(row._data), left=Uint32Array.from(l._data), right=Uint32Array.from(r._data);
    row.resize(20,cell); row.resize(42,cell);
    assert.deepEqual(row._data.slice(0,60),before.slice(0,60));
    row.resize(90,cell); row.resize(8,cell); row.cleanupMemory();
    assert.deepEqual(row._data.slice(0,24),before.slice(0,24));
    row.copyFrom(r); assert.equal(row.translateToString(true),r.translateToString(true));
    row.setCellFromCodepoint(0,65,1,cell);
    assert.deepEqual(l._data,left); assert.deepEqual(r._data,right);
    console.log(JSON.stringify({variant,decoded:data.length,retained:rows.length,backings:stores.size}));
    term.dispose();
}
