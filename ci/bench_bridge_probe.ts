// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// Imported only when preparing the diagnostic checkout. No strong reference to a payload is stored.
type Packet = { channel: number; observed: boolean; remaining: number; completedAt: number };
type Witness = { ref: WeakRef<ArrayBuffer>; packet: Packet };
const packets = new WeakMap<ArrayBufferLike, Packet>();
const createCounts = () => ({
  messages: 0, received: 0, submitted: 0, parsed: 0, sameBacking: 0, unmatched: 0,
  crossChannel: 0, inlineMessages: 0, emptyMessages: 0, peakPending: 0, peakBeforeSubmit: 0,
  peakInXterm: 0, duplicateBacking: 0, underflow: 0, oldSubmissions: 0,
});
const incoming = new Map<number, {bytes:number; nonempty:number}>();
const channels = new Map<number, ReturnType<typeof createCounts>>();
const sites = { recycle: 0, clone: 0, dimState: 0, posState: 0, dimensionObjects: 0, positionObjects: 0, domSpan: 0 };
const history: unknown[] = [];
const time = () => Math.round(performance.timeOrigin + performance.now());
let selected: ReadonlySet<number> | undefined;
let watches: Witness[] = [];
let droppedWitnesses = 0;
let outstanding = 0, peakOutstanding = 0;
declare global { var tauminusAllocCount: typeof sites | undefined; }

export function receive(channel: number, buffer: ArrayBuffer) {
  let total = incoming.get(channel);
  if (!total) { total = {bytes:0, nonempty:0}; incoming.set(channel, total); }
  total.bytes += buffer.byteLength;
  if (buffer.byteLength) total.nonempty++;
  const prior = packets.get(buffer);
  const packet = {channel, observed:selected?.has(channel) === true, remaining: buffer.byteLength, completedAt: 0};
  packets.set(buffer, packet);
  if (!selected?.has(channel)) return;
  const s = channels.get(channel)!;
  s.messages++;
  s.received += buffer.byteLength;
  s.duplicateBacking += Number(prior !== undefined);
  s.emptyMessages += Number(buffer.byteLength === 0);
  s.inlineMessages += Number(buffer.byteLength < 1024);
  s.peakPending = Math.max(s.peakPending, s.received - s.parsed);
  s.peakBeforeSubmit = Math.max(s.peakBeforeSubmit, s.received - s.submitted);
  outstanding += buffer.byteLength;
  peakOutstanding = Math.max(peakOutstanding, outstanding);
  if (buffer.byteLength && s.messages % 8 === 1) {
    if (watches.length < 8192) watches.push({ref:new WeakRef(buffer), packet});
    else droppedWitnesses++;
  }
}

// The completion callback captures only counters. Capturing the chunk here would change its lifetime.
function completion(s: ReturnType<typeof createCounts>, size: number, packet: Packet | undefined) {
  return () => {
    s.parsed += size;
    outstanding -= size;
    if (!packet) return;
    packet.remaining -= size;
    if (packet.remaining === 0) packet.completedAt = time();
    if (packet.remaining < 0) s.underflow++;
  };
}
export function submit(channel: number | undefined, chunk: Uint8Array) {
  if (channel === undefined || !selected?.has(channel)) return;
  const s = channels.get(channel)!;
  const p = packets.get(chunk.buffer);
  if (p && !p.observed) { s.oldSubmissions += chunk.byteLength; return; }
  s.submitted += chunk.byteLength;
  s.peakInXterm = Math.max(s.peakInXterm, s.submitted - s.parsed);
  if (!p) s.unmatched += chunk.byteLength;
  else if (p.channel !== channel) s.crossChannel += chunk.byteLength;
  else s.sameBacking += chunk.byteLength;
  return completion(s, chunk.byteLength, p);
}
export function beginBridge(ids: (number | undefined)[]) {
  if (ids.length !== 4 || ids.some(id => id === undefined) || new Set(ids).size !== 4)
    throw new Error("Expected four distinct local terminal output channels");
  const valid = ids as number[];
  selected = new Set(valid);
  for (const id of valid) channels.set(id, createCounts());
  globalThis.tauminusAllocCount = sites;
  sampleBridge();
}
export function sampleBridge() {
  const t = time();
  let aliveBytes = 0, after2s = 0, after10s = 0, oldestMs = 0;
  watches = watches.filter(({ref, packet}) => {
    const buffer = ref.deref();
    if (!buffer) return false;
    aliveBytes += buffer.byteLength;
    if (packet.completedAt) {
      const age = t - packet.completedAt;
      oldestMs = Math.max(oldestMs, age);
      if (age > 2000) after2s += buffer.byteLength;
      if (age > 10000) after10s += buffer.byteLength;
    }
    return true;
  });
  history.push({t, liveWitnesses:watches.length, aliveBytes, after2s, after10s, oldestMs,
    droppedWitnesses, outstanding, peakOutstanding, sites:{...sites},
    channels:[...channels].map(([id,s])=>({id,...s, lifetime:{...incoming.get(id)}}))});
}
export function finishBridge() {
  sampleBridge();
  selected = undefined;
  globalThis.tauminusAllocCount = undefined;
  return history;
}
